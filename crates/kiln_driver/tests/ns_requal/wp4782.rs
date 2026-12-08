//! WP-4782: default-template-argument reachability across variable templates,
//! alias templates, function templates (deduction fallback, non-deduced braced
//! init, parameter packs, overloads, address-of), out-of-line member templates,
//! template bodies instantiated after the edit point, and friend declarations
//! (`[temp.param]/14`, `[temp.arg]/4`, `[temp.deduct]/5`, `[temp.deduct.call]/1`,
//! `[temp.deduct.decl]`, `[temp.alias]`).

use std::fmt::Write as _;
use std::ops::Range;
use std::process::Command;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, view_steps};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorForm, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Span;

use super::{Scratch, ns, parse_at_compat, row, spell};

const FORMS: [MemberDeclaratorForm; 3] = [
    MemberDeclaratorForm::Unrooted,
    MemberDeclaratorForm::ParenthesizedRooted,
    MemberDeclaratorForm::TrailingReturn,
];

fn offsets(fe: &FrontEnd<'_, '_>, span: Span) -> Range<usize> {
    let off = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    off(span.lo)..off(span.hi)
}

fn apply_edits(source: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    let mut out = source.to_owned();
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

fn clang_compile_and_run(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("wp4782-ok-{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {compiler} check for {label}: {e}");
            return;
        }
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} {label} returned {status}:\n{source}");
}

fn clang_must_reject(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("wp4782-rej-{label}-{compat}.cpp"), source);
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).args(["-std=c++20", "-fsyntax-only"]).arg(&path).output() {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping {compiler} reject check for {label}: {e}");
                return;
            }
            Err(e) => panic!("{compiler} {label}: {e}"),
        };
    assert!(
        !output.status.success(),
        "{compiler} {label} unexpectedly accepted ill-formed edit:\n{source}"
    );
}

fn apply_declarator_form(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    edit: &kiln_driver::MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    written_id: &str,
    skip: usize,
) -> Vec<(Range<usize>, String)> {
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&source[id.clone()], written_id);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != MemberDeclaratorForm::Unrooted);
    let mut qualified = format!("{prefix}{}", &written_id[skip..]);
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id, qualified)];
    if let Some((return_type, insert)) = edit.trailing_return {
        assert_eq!(form, MemberDeclaratorForm::TrailingReturn);
        let returning = offsets(fe, return_type);
        let insert_off = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        edits.push((insert_off..insert_off, format!(" -> {}", &source[returning.clone()])));
        edits.push((returning, "auto".to_owned()));
    } else {
        assert_ne!(form, MemberDeclaratorForm::TrailingReturn);
    }
    edits
}

/// Returns the `nth` (0-based, declaration order) lexical member of `ns_decl`
/// (including out-of-line member template definitions written inside `ns_decl`)
/// whose identifier matches `name`.
fn nth_lex_member(
    ast: &kiln_ast::Ast,
    ns_decl: kiln_ast::DeclId,
    name: &str,
    nth: usize,
) -> kiln_ast::DeclId {
    let primary_ns = ast.primary_context(ns_decl);
    ast.decls
        .ids()
        .filter(|&d| {
            let Some(lex) = ast.decls.lexical_ctx(d) else { return false };
            if ast.primary_context(lex) != primary_ns {
                return false;
            }
            if ast.described_template(d).is_some() {
                return false;
            }
            let dn = ast.decls.get(d).name();
            dn.as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing lexical member {name}[{nth}]"))
}

fn assert_all_forms_refuse(
    session: &RequalSession<'_, '_>,
    def_id: kiln_ast::written_refs::WrittenRefId,
    n_ns: NsRef,
    ctx: &str,
) {
    assert!(
        respell_admissible(session, def_id, 1, n_ns, false).is_err(),
        "{ctx}: plain N::g must refuse"
    );
    for form in FORMS {
        assert!(
            respell_namespace_declarator_admissible(session, def_id, 1, n_ns, form).is_err(),
            "{ctx} {form:?}: declarator N::g must refuse"
        );
    }
}

struct RefuseCase {
    label: &'static str,
    source: &'static str,
    edited: &'static str,
    target_name: &'static str,
    target_nth: usize,
    add_to_ns: Option<&'static str>,
    also_unplaced: bool,
}

fn run_refuse_case(scratch: &Scratch, case: &RefuseCase) {
    let file = scratch.write(&format!("wp4782-{}.cpp", case.label), case.source);
    let orig_runnable = format!("{}int main() {{ return 0; }}\n", case.source);
    for compat in [19, 22] {
        clang_compile_and_run(scratch, &format!("orig-{}", case.label), &orig_runnable, compat);
        clang_must_reject(scratch, case.label, case.edited, compat);
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_lex_member(ast, n_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove_arr = [(n_ns, target)];
            let add_arr = case.add_to_ns.map(|dst| [(NsRef::Real(ns(ast, &[dst])), target)]);
            let cf = NsCounterfactual {
                remove: &remove_arr,
                add: add_arr.as_ref().map_or(&[][..], |a| &a[..]),
                ..NsCounterfactual::NONE
            };
            if let Some(paste_off) = case.source.find("/*P*/")
                && case.add_to_ns.is_some()
            {
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let places = [(target, paste_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|r| panic!("{}: with_placements {r:?}", case.label));
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} placed c{compat}", case.label),
                );
            } else {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
            if case.also_unplaced {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
        });
    }
}

struct ControlCase {
    label: &'static str,
    source: &'static str,
    edited_template: &'static str,
    target_name: &'static str,
    target_nth: usize,
    add_to_ns: Option<&'static str>,
}

fn run_control_case(scratch: &Scratch, case: &ControlCase) {
    let file = scratch.write(&format!("wp4782-ctrl-{}.cpp", case.label), case.source);
    for compat in [19, 22] {
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_lex_member(ast, n_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove_arr = [(n_ns, target)];
            let add_arr = case.add_to_ns.map(|dst| [(NsRef::Real(ns(ast, &[dst])), target)]);
            let cf = NsCounterfactual {
                remove: &remove_arr,
                add: add_arr.as_ref().map_or(&[][..], |a| &a[..]),
                ..NsCounterfactual::NONE
            };
            let places_arr =
                case.source.find("/*P*/").filter(|_| case.add_to_ns.is_some()).map(|paste_off| {
                    let paste_loc =
                        fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                    [(target, paste_loc)]
                });
            let session = if let Some(places) = places_arr.as_ref() {
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, places)
                    .unwrap_or_else(|r| panic!("{}: with_placements {r:?}", case.label))
            } else {
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf)
            };
            let _ = respell_admissible(&session, def_id, 1, n_ns, false)
                .unwrap_or_else(|r| panic!("{} plain c{compat}: {r:?}", case.label));
            for form in FORMS {
                let edit = respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form)
                    .unwrap_or_else(|r| panic!("{} {form:?} c{compat}: {r:?}", case.label));
                let edits = apply_declarator_form(fe, case.source, &edit, form, "N::g", 3);
                let patched_orig = apply_edits(case.source, edits);
                let g_line = patched_orig
                    .lines()
                    .find(|l| l.contains("N::g") && l.contains("{}"))
                    .expect("respelled g line");
                let edited = case.edited_template.replace("/*G*/", g_line);
                clang_compile_and_run(
                    scratch,
                    &format!("{}-{form:?}", case.label),
                    &edited,
                    compat,
                );
            }
        });
    }
}

/// Known accepted over-refusal (R* in `docs/design/wp-4782-deduced-parameters.md`):
/// clang 19/22 compiles and runs BOTH the original and the edited program, while
/// kiln intentionally refuses the edit under rules O/V/N/S.
struct OverRefusalCase {
    label: &'static str,
    source: &'static str,
    edited: &'static str,
    target_name: &'static str,
    target_nth: usize,
    add_to_ns: Option<&'static str>,
}

fn run_over_refusal_case(scratch: &Scratch, case: &OverRefusalCase) {
    let file = scratch.write(&format!("wp4782-rstar-{}.cpp", case.label), case.source);
    let orig_runnable = format!("{}int main() {{ return 0; }}\n", case.source);
    let edited_runnable = format!("{}int main() {{ return 0; }}\n", case.edited);
    for compat in [19, 22] {
        clang_compile_and_run(
            scratch,
            &format!("rstar-orig-{}", case.label),
            &orig_runnable,
            compat,
        );
        clang_compile_and_run(
            scratch,
            &format!("rstar-edited-{}", case.label),
            &edited_runnable,
            compat,
        );
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_lex_member(ast, n_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove_arr = [(n_ns, target)];
            let add_arr = case.add_to_ns.map(|dst| [(NsRef::Real(ns(ast, &[dst])), target)]);
            let cf = NsCounterfactual {
                remove: &remove_arr,
                add: add_arr.as_ref().map_or(&[][..], |a| &a[..]),
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert_all_forms_refuse(
                &session,
                def_id,
                n_ns,
                &format!("{} rstar c{compat}", case.label),
            );
        });
    }
}

// =========================================================================
// 1. Variable templates ([temp.param]/14, [temp.arg]/4)
// =========================================================================

const VAR_TMPL_REFUSE: &[RefuseCase] = &[
    // Empty `v<>` relying on 1st redecl's `T = int`, moved after use (placed + unplaced).
    RefuseCase {
        label: "var_tmpl_empty_move_after",
        source: "namespace N {\n\
                     template<class T = int> extern const int v;\n\
                     template<class T> constexpr int v = sizeof(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<>;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> constexpr int v = sizeof(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<>;\n\
                     namespace N { template<class T = int> extern const int v; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Empty `v<>` with 1st redecl removed.
    RefuseCase {
        label: "var_tmpl_empty_remove",
        source: "namespace N {\n\
                     template<class T = int> extern const int v;\n\
                     template<class T> constexpr int v = sizeof(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<>;\n",
        edited: "namespace N {\n\
                     template<class T> constexpr int v = sizeof(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<>;\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Partial explicit arg `v<char>` falling back to 2nd param `U = int` (placed + unplaced).
    RefuseCase {
        label: "var_tmpl_partial_explicit_move_after",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<char>;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<char>;\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Variable template with partial specialization `v<T*, int>`, `v<int*>` relying on `U = int`.
    RefuseCase {
        label: "var_tmpl_partial_spec_move_after",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = 1;\n\
                     template<class T> constexpr int v<T*, int> = 2;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<int*>;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> constexpr int v = 1;\n\
                     template<class T> constexpr int v<T*, int> = 2;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<int*>;\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Moving user declaration `N::r` ahead of 2nd redecl supplying `U = int` (placed + unplaced).
    RefuseCase {
        label: "var_tmpl_move_user_ahead_of_default",
        source: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     /*P*/\n\
                     template<class T, class U = int> extern const int v;\n\
                     int r = v<char>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     int r = v<char>;\n\
                     template<class T, class U = int> extern const int v;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
];

// =========================================================================
// 2. Alias templates ([temp.alias], [dcl.typedef]/3, [temp.param]/14)
//    Note: redeclaring an alias template with a different underlying type or
//    redefining the same default template argument is ill-formed in C++.
//    Clang 19/22 and Kiln accept redeclaring an alias template with the same
//    underlying type (`template<class T = int> using A = T; template<class T>
//    using A = T;`), and alias templates also depend on underlying template
//    defaults in their RHS or template-parameter defaults.
// =========================================================================

const ALIAS_TMPL_REFUSE: &[RefuseCase] = &[
    // Same-RHS alias template redecl supplying `T = int`, moved after `A<>` (placed + unplaced).
    RefuseCase {
        label: "alias_tmpl_redecl_move_after",
        source: "namespace N {\n\
                     template<class T = int> using A = T;\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x = 0;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x = 0;\n\
                     namespace N { template<class T = int> using A = T; }\n",
        target_name: "A",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Same-RHS alias template redecl supplying `T = int` removed.
    RefuseCase {
        label: "alias_tmpl_redecl_remove",
        source: "namespace N {\n\
                     template<class T = int> using A = T;\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x = 0;\n",
        edited: "namespace N {\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x = 0;\n",
        target_name: "A",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Alias template RHS `using A = C<T>;` relying on `C`'s 2nd default `U = int`.
    RefuseCase {
        label: "alias_tmpl_rhs_omitting_class_default",
        source: "namespace N {\n\
                     template<class T, class U = int> struct C;\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class T> using A = C<T>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::A<char>::v;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class T> using A = C<T>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::A<char>::v;\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Alias template's own default template argument `U = C<>` relying on `C`'s default.
    RefuseCase {
        label: "alias_tmpl_param_default_uses_class_default",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     template<class U = C<>> using A = U;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> struct C {};\n\
                     template<class U = C<>> using A = U;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<> x;\n\
                     namespace N { template<class T = int> struct C; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Moving alias template `A` ahead of `C`'s default-supplying redeclaration.
    RefuseCase {
        label: "alias_tmpl_moved_ahead_of_underlying_default",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     /*P*/\n\
                     template<class T, class U = int> struct C;\n\
                     template<class T> using A = C<T>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T> using A = C<T>;\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "A",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
];

// =========================================================================
// 3. Function templates ([temp.param]/14, [temp.arg]/4, [temp.deduct]/5)
// =========================================================================

const FN_TMPL_REFUSE: &[RefuseCase] = &[
    // Zero-arg call `N::f()` falling back to default template argument `T = int`.
    RefuseCase {
        label: "fn_tmpl_zero_arg_deduction_fallback",
        source: "namespace N {\n\
                     template<class T = int> int f();\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f();\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f();\n\
                     namespace N { template<class T = int> int f(); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Explicit empty template-id `N::f<>()` relying on `T = int`.
    RefuseCase {
        label: "fn_tmpl_empty_angle_call",
        source: "namespace N {\n\
                     template<class T = int> int f();\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<>();\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<>();\n\
                     namespace N { template<class T = int> int f(); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Partial explicit template-id `N::f<char>()` relying on `U = int`.
    RefuseCase {
        label: "fn_tmpl_partial_explicit_call",
        source: "namespace N {\n\
                     template<class T, class U = int> int f();\n\
                     template<class T, class U> int f() { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<char>();\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> int f() { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<char>();\n\
                     namespace N { template<class T, class U = int> int f(); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Non-deduced braced-init-list `N::f({})` falling back to `T = int` ([temp.deduct.call]/1),
    // remove-only so only default-reachability decides (pairs with control `fn_tmpl_braced_init_explicit_arg`).
    RefuseCase {
        label: "fn_tmpl_braced_init_nondeduced",
        source: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     template<class T = int> int f(T x);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({});\n",
        edited: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({});\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Non-deduced braced-init-list `N::f({})`: moving caller `r` ahead of 2nd `f` supplying `T = int` (placed + unplaced).
    RefuseCase {
        label: "fn_tmpl_braced_init_move_caller_ahead",
        source: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     /*P*/\n\
                     template<class T = int> int f(T x);\n\
                     int r = f({});\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     int r = f({});\n\
                     template<class T = int> int f(T x);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Parameter pack before defaulted parameter `f(Ts..., U = 0)` called as `N::f(1, 2)` (remove-only).
    RefuseCase {
        label: "fn_tmpl_pack_plus_default_param",
        source: "namespace N {\n\
                     template<class... Ts, class U> int f(Ts... xs) { return sizeof...(xs) + sizeof(U); }\n\
                     template<class... Ts, class U = int> int f(Ts... xs);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, 2);\n",
        edited: "namespace N {\n\
                     template<class... Ts, class U> int f(Ts... xs) { return sizeof...(xs) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, 2);\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Function template overload set: 0-arg overload uses default `T = int` (remove-only).
    RefuseCase {
        label: "fn_tmpl_overload_selects_defaulted",
        source: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T = int> int f();\n\
                     template<class T> int f(T) { return sizeof(T) + 1; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f();\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T> int f(T) { return sizeof(T) + 1; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f();\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Address-of `&N::f<>` relying on `T = int` (remove-only).
    RefuseCase {
        label: "fn_tmpl_addr_of_empty_angle",
        source: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T = int> int f();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int (*p)() = &N::f<>;\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int (*p)() = &N::f<>;\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Bare function-pointer conversion `int (*p)() = N::f;` falling back to `T = int` (remove-only).
    RefuseCase {
        label: "fn_tmpl_addr_of_bare",
        source: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T = int> int f();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int (*p)() = N::f;\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int (*p)() = N::f;\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Braced-init-list `{1, 2}` passed to `T` where `T` defaults to a class with a
    // `std::initializer_list<int>` constructor: per `[temp.deduct.call]/1` and
    // `[temp.deduct.type]/5.7`, `{1, 2}` is a non-deduced context for plain `T`.
    RefuseCase {
        label: "fn_tmpl_braced_init_list_ctor_class_remove",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct V { V(std::initializer_list<int>) {} };\n\
                     template<class T = V> int f(T);\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n",
        edited: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct V { V(std::initializer_list<int>) {} };\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Same initializer_list-ctor class case: placed and unplaced move of default-bearing `f` after call.
    RefuseCase {
        label: "fn_tmpl_braced_init_list_ctor_class_move_after",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct V { V(std::initializer_list<int>) {} };\n\
                     template<class T = V> int f(T);\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct V { V(std::initializer_list<int>) {} };\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n\
                     namespace N { template<class T = V> int f(T); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Braced-init-list `{1, 2}` passed to plain `T` defaulting directly to `std::initializer_list<int>`
    // (`CXXStdInitializerListExpr` with non-`initializer_list<P'>` pattern parameter type `T`).
    RefuseCase {
        label: "fn_tmpl_braced_init_list_default_std_init_list_remove",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     template<class T = std::initializer_list<int>> int f(T);\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n",
        edited: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Overload-set argument (multiple non-template functions `h(int)`, `h(double)`):
    // non-deduced per `[temp.deduct.call]/6`, `[temp.deduct.type]/5.6` (remove-only).
    RefuseCase {
        label: "fn_tmpl_overload_set_arg_remove",
        source: "namespace N {\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        edited: "namespace N {\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Overload-set argument with `&N::h`: placed and unplaced move of default-bearing `f` after call.
    RefuseCase {
        label: "fn_tmpl_overload_set_addr_arg_move_after",
        source: "namespace N {\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::h);\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::h);\n\
                     namespace N { template<class T = int> int f(void (*)(T)); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Function-template argument (`template<class U> void h(U){}`) without explicit args:
    // non-deduced per `[temp.deduct.call]/6`, `[temp.deduct.type]/5.6` (remove-only).
    RefuseCase {
        label: "fn_tmpl_fn_template_arg_remove",
        source: "namespace N {\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     template<class U> void h(U) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        edited: "namespace N {\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     template<class U> void h(U) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Function-template argument with `&N::h`: placed and unplaced move of default-bearing `f` after call.
    RefuseCase {
        label: "fn_tmpl_fn_template_addr_arg_move_after",
        source: "namespace N {\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     template<class U> void h(U) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::h);\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     template<class U> void h(U) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::h);\n\
                     namespace N { template<class T = int> int f(void (*)(T)); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Static member overload-set argument (`&N::S::m`): non-deduced per `[temp.deduct.call]/6`.
    RefuseCase {
        label: "fn_tmpl_member_overload_set_arg_remove",
        source: "namespace N {\n\
                     struct S {\n\
                       static void m(int) {}\n\
                       static void m(double) {}\n\
                     };\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::S::m);\n",
        edited: "namespace N {\n\
                     struct S {\n\
                       static void m(int) {}\n\
                       static void m(double) {}\n\
                     };\n\
                     template<class T> int f(void (*)(T)) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::S::m);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
];

// =========================================================================
// 4. Member templates defined out of class ([temp.param]/14, [temp.mem])
// =========================================================================

const MEMBER_TMPL_REFUSE: &[RefuseCase] = &[
    // Move caller `h` ahead of out-of-line member class template `S::M` supplying `T = int`.
    RefuseCase {
        label: "mem_class_tmpl_ool_default_move_caller_ahead",
        source: "namespace N {\n\
                     struct S { template<class T> struct M; };\n\
                     /*P*/\n\
                     template<class T = int> struct S::M { static constexpr int v = sizeof(T); };\n\
                     int h() { return S::M<>::v; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T> struct M; };\n\
                     int h() { return S::M<>::v; }\n\
                     template<class T = int> struct S::M { static constexpr int v = sizeof(T); };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Move caller `h` ahead of out-of-line static member function template `S::f` supplying `T = int`.
    RefuseCase {
        label: "mem_fn_static_ool_default_move_caller_ahead",
        source: "namespace N {\n\
                     struct S { template<class T> static int f(); };\n\
                     /*P*/\n\
                     template<class T = int> int S::f() { return sizeof(T); }\n\
                     int h() { return S::f(); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T> static int f(); };\n\
                     int h() { return S::f(); }\n\
                     template<class T = int> int S::f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Move caller `h` ahead of out-of-line non-static member function template `S::f` supplying `T = int`.
    RefuseCase {
        label: "mem_fn_nonstatic_ool_default_move_caller_ahead",
        source: "namespace N {\n\
                     struct S { template<class T> int f() const; };\n\
                     /*P*/\n\
                     template<class T = int> int S::f() const { return sizeof(T); }\n\
                     int h(S s) { return s.f(); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T> int f() const; };\n\
                     int h(S s) { return s.f(); }\n\
                     template<class T = int> int S::f() const { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Move caller `h` ahead of out-of-line static member variable template `S::v` supplying `T = int`.
    RefuseCase {
        label: "mem_var_tmpl_ool_default_move_caller_ahead",
        source: "namespace N {\n\
                     struct S { template<class T> static const int v; };\n\
                     /*P*/\n\
                     template<class T = int> const int S::v = sizeof(T);\n\
                     int h() { return S::v<>; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T> static const int v; };\n\
                     int h() { return S::v<>; }\n\
                     template<class T = int> const int S::v = sizeof(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Overloaded member function template called via `s.m(x)` (`MemberExpr` overload) inside
    // uninstantiated template `use`, moved ahead of out-of-line `S::m` supplying `U = int`.
    RefuseCase {
        label: "mem_fn_overloaded_in_template_body",
        source: "namespace N {\n\
                     struct S {\n\
                       template<class T, class U> int m(T) const;\n\
                       int m(int, int) const;\n\
                     };\n\
                     /*P*/\n\
                     template<class T, class U = int> int S::m(T) const { return sizeof(T) + sizeof(U); }\n\
                     template<class X> int use(S s, X x) { return s.m(x); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S {\n\
                       template<class T, class U> int m(T) const;\n\
                       int m(int, int) const;\n\
                     };\n\
                     template<class X> int use(S s, X x) { return s.m(x); }\n\
                     template<class T, class U = int> int S::m(T) const { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int run() { return N::use(N::S{}, 'a'); }\n",
        target_name: "use",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Dependent template args `s.template m<X>(x)` (`CXXDependentScopeMemberExpr`) in template
    // `use`, moved ahead of out-of-line `S::m` supplying `U = int`.
    RefuseCase {
        label: "mem_fn_dep_targs_in_template_body",
        source: "namespace N {\n\
                     struct S { template<class T, class U> int m(T) const; };\n\
                     /*P*/\n\
                     template<class T, class U = int> int S::m(T) const { return sizeof(T) + sizeof(U); }\n\
                     template<class X> int use(S s, X x) { return s.template m<X>(x); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T, class U> int m(T) const; };\n\
                     template<class X> int use(S s, X x) { return s.template m<X>(x); }\n\
                     template<class T, class U = int> int S::m(T) const { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int run() { return N::use(N::S{}, 'a'); }\n",
        target_name: "use",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
];

// =========================================================================
// 5. Uses inside templates instantiated after the edit point
// =========================================================================

const INST_AFTER_EDIT_REFUSE: &[RefuseCase] = &[
    // Non-dependent `C<>` inside template `Use`, instantiated after paste point `/*P*/`.
    RefuseCase {
        label: "tmpl_nondep_class_inst_after_paste",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C { static constexpr int v = sizeof(T); };\n\
                     template<class X> struct Use { C<> c; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     N::Use<char> u;\n",
        edited: "namespace N {\n\
                     template<class T> struct C { static constexpr int v = sizeof(T); };\n\
                     template<class X> struct Use { C<> c; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { template<class T = int> struct C; }\n\
                     N::Use<char> u;\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Dependent `C<X>` inside template `Use`, instantiated after paste point `/*P*/`.
    RefuseCase {
        label: "tmpl_dep_class_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U = int> struct C;\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class X> struct Use { C<X> c; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     N::Use<char> u;\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class X> struct Use { C<X> c; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { template<class T, class U = int> struct C; }\n\
                     N::Use<char> u;\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Dependent `v<X>` inside template `use_v`, instantiated after paste point `/*P*/`.
    RefuseCase {
        label: "tmpl_dep_var_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     template<class X> int use_v() { return v<X>; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     int r = N::use_v<char>();\n",
        edited: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     template<class X> int use_v() { return v<X>; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n\
                     int r = N::use_v<char>();\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Dependent `f(x)` inside template `use_f`, instantiated after paste point `/*P*/`.
    RefuseCase {
        label: "tmpl_dep_fn_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U = int> int f(T);\n\
                     template<class T, class U> int f(T) { return sizeof(T) + sizeof(U); }\n\
                     template<class X> int use_f(X x) { return f(x); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     int r = N::use_f('a');\n",
        edited: "namespace N {\n\
                     template<class T, class U> int f(T) { return sizeof(T) + sizeof(U); }\n\
                     template<class X> int use_f(X x) { return f(x); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { template<class T, class U = int> int f(T); }\n\
                     int r = N::use_f('a');\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Move `constexpr` variable `r` (instantiating `use_m(S{})`) ahead of out-of-line `S::m` default.
    RefuseCase {
        label: "tmpl_dep_member_constexpr_inst_before_default",
        source: "namespace N {\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<>(); }\n\
                     struct S { template<class T> constexpr int m() const; };\n\
                     /*P*/\n\
                     template<class T = int> constexpr int S::m() const { return sizeof(T); }\n\
                     constexpr int r = use_m(S{});\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<>(); }\n\
                     struct S { template<class T> constexpr int m() const; };\n\
                     constexpr int r = use_m(S{});\n\
                     template<class T = int> constexpr int S::m() const { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
];

// =========================================================================
// 6. Friend declarations ([class.friend], [temp.friend], [temp.param]/14)
// =========================================================================

const FRIEND_REFUSE: &[RefuseCase] = &[
    // `friend struct N::C<>;` loses `T = int` when 1st `C` moves after `Host`.
    RefuseCase {
        label: "friend_class_tmpl_id_move_default_after",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend struct N::C<>; };\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend struct N::C<>; };\n\
                     namespace N { template<class T = int> struct C; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // `friend int N::f<>();` loses `T = int` when 1st `f` is removed (remove-only).
    RefuseCase {
        label: "friend_fn_tmpl_id_remove_default",
        source: "namespace N {\n\
                     template<class T = int> int f();\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend int N::f<>(); };\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend int N::f<>(); };\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // `friend int N::f<>();` after an earlier explicit instantiation `N::f<int>()` (remove-only).
    RefuseCase {
        label: "friend_fn_tmpl_id_after_prior_inst",
        source: "namespace N {\n\
                     template<class T = int> int f();\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int first = N::f<int>();\n\
                     struct Host { friend int N::f<>(); };\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int first = N::f<int>();\n\
                     struct Host { friend int N::f<>(); };\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // Moving `Host` (containing `friend struct C<>;`) ahead of `C`'s default-bearing redecl.
    RefuseCase {
        label: "friend_class_tmpl_id_move_host_ahead_of_default",
        source: "namespace N {\n\
                     template<class T> struct C;\n\
                     /*P*/\n\
                     template<class T = int> struct C {};\n\
                     struct Host { friend struct C<>; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T> struct C;\n\
                     struct Host { friend struct C<>; };\n\
                     template<class T = int> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "Host",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Moving `Host` (containing `friend int f<>();` with default on 1st `f` inside `N`) unplaced,
    // and placed ahead of 2nd `f` when `f` has default on 2nd decl (or `f` moved after `Host`).
    RefuseCase {
        label: "friend_fn_tmpl_id_move_host_ahead_of_default",
        source: "namespace N {\n\
                     template<class T = int> int f();\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     struct Host { friend int f<>(); };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     struct Host { friend int f<>(); };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { template<class T = int> int f(); }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Dependent `friend int N::f<U>();` inside a class template relying on `V = int` (remove-only).
    RefuseCase {
        label: "friend_fn_tmpl_dep_in_class_tmpl",
        source: "namespace N {\n\
                     template<class T, class V = int> int f();\n\
                     template<class T, class V> int f() { return sizeof(T) + sizeof(V); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<class U> struct Host { friend int N::f<U>(); };\n\
                     Host<char> h;\n",
        edited: "namespace N {\n\
                     template<class T, class V> int f() { return sizeof(T) + sizeof(V); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<class U> struct Host { friend int N::f<U>(); };\n\
                     Host<char> h;\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
];

// =========================================================================
// Controls across ALL 6 categories: must certify and compile+run cleanly!
// =========================================================================

const WP4782_CONTROLS: &[ControlCase] = &[
    // 1. Variable template: all args supplied explicitly.
    ControlCase {
        label: "var_tmpl_partial_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<char, double>;\n\
                     namespace N { /*P*/ }\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::v<char, double>;\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n\
                     int main() { return r == sizeof(char) + sizeof(double) ? 0 : 1; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 1b. Variable template: default-bearing redecl moved to paste point STILL before use.
    ControlCase {
        label: "var_tmpl_default_stays_before_use",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     /*P*/\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<char>;\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     template<class T, class U = int> extern const int v;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::v<char>;\n\
                     int main() { return r == sizeof(char) + sizeof(int) ? 0 : 1; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 1c. Variable template partial specialization: all args explicit.
    ControlCase {
        label: "var_tmpl_partial_spec_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = 1;\n\
                     template<class T> constexpr int v<T*, int> = 2;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::v<int*, int>;\n\
                     namespace N { /*P*/ }\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> constexpr int v = 1;\n\
                     template<class T> constexpr int v<T*, int> = 2;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::v<int*, int>;\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n\
                     int main() { return r == 2 ? 0 : 1; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 2a. Alias template redecl: explicit arg supplied `N::A<char>`.
    ControlCase {
        label: "alias_tmpl_redecl_explicit_arg",
        source: "namespace N {\n\
                     template<class T = int> using A = T;\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::A<char> x = 'z';\n\
                     namespace N { /*P*/ }\n",
        edited_template: "namespace N {\n\
                     template<class T> using A = T;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     N::A<char> x = 'z';\n\
                     namespace N { template<class T = int> using A = T; }\n\
                     int main() { return x == 'z' ? 0 : 1; }\n",
        target_name: "A",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 2b. Alias template RHS supplies all args of underlying `C<T, double>`.
    ControlCase {
        label: "alias_tmpl_rhs_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U = int> struct C;\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class T> using A = C<T, double>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::A<char>::v;\n\
                     namespace N { /*P*/ }\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class T> using A = C<T, double>;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::A<char>::v;\n\
                     namespace N { template<class T, class U = int> struct C; }\n\
                     int main() { return r == sizeof(char) + sizeof(double) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 3a. Function template: braced init with explicit arg `N::f<int>({})` (remove-only).
    ControlCase {
        label: "fn_tmpl_braced_init_explicit_arg",
        source: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     template<class T = int> int f(T x);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<int>({});\n",
        edited_template: "namespace N {\n\
                     template<class T> int f(T x) { return sizeof(T) + int(x); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f<int>({});\n\
                     int main() { return r == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 3b. Function template overloads: call selects 1-arg deduced overload (not defaulted 0-arg, remove-only).
    ControlCase {
        label: "fn_tmpl_overload_selects_deduced",
        source: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T = int> int f();\n\
                     template<class T> int f(T) { return sizeof(T) + 1; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1);\n",
        edited_template: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T> int f(T) { return sizeof(T) + 1; }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f(1);\n\
                     int main() { return r == sizeof(int) + 1 ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 3c. Explicit specialization of `template<class T = int> T f();` deduces `T` from return type (remove-only).
    ControlCase {
        label: "fn_tmpl_expl_spec_ret_deduced",
        source: "namespace N {\n\
                     template<class T> T f() { return T{}; }\n\
                     template<class T = int> T f();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<> int N::f<>() { return 42; }\n",
        edited_template: "namespace N {\n\
                     template<class T> T f() { return T{}; }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     template<> int N::f<>() { return 42; }\n\
                     int main() { return N::f<int>() == 42 ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 4a. Member function template defined out of class: caller `h` supplies explicit `S::f<char>()`
    //     and moves ahead of out-of-line default-supplying `S::f`.
    ControlCase {
        label: "mem_fn_ool_explicit_arg",
        source: "namespace N {\n\
                     struct S { template<class T> static int f(); };\n\
                     /*P*/\n\
                     template<class T = int> int S::f() { return sizeof(T); }\n\
                     int h() { return S::f<char>(); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "namespace N {\n\
                     struct S { template<class T> static int f(); };\n\
                     int h() { return S::f<char>(); }\n\
                     template<class T = int> int S::f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int main() { return N::h() == sizeof(char) ? 0 : 1; }\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 4b. Member class template defined out of class: pointer `p` supplies explicit `S::M<char>`
    //     and moves ahead of out-of-line default-supplying `S::M`.
    ControlCase {
        label: "mem_class_tmpl_ool_explicit_arg",
        source: "namespace N {\n\
                     struct S { template<class T> struct M; };\n\
                     /*P*/\n\
                     template<class T = int> struct S::M { static constexpr int v = sizeof(T); };\n\
                     S::M<char> *p = nullptr;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "namespace N {\n\
                     struct S { template<class T> struct M; };\n\
                     S::M<char> *p = nullptr;\n\
                     template<class T = int> struct S::M { static constexpr int v = sizeof(T); };\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int main() { return N::p == nullptr ? 0 : 1; }\n",
        target_name: "p",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 4c. Member variable template defined out of class: caller `h` supplies explicit `S::v<char>`
    //     and moves ahead of out-of-line default-supplying `S::v`.
    ControlCase {
        label: "mem_var_tmpl_ool_explicit_arg",
        source: "namespace N {\n\
                     struct S { template<class T> static const int v; };\n\
                     /*P*/\n\
                     template<class T = int> const int S::v = sizeof(T);\n\
                     int h() { return S::v<char>; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "namespace N {\n\
                     struct S { template<class T> static const int v; };\n\
                     int h() { return S::v<char>; }\n\
                     template<class T = int> const int S::v = sizeof(T);\n\
                     template const int S::v<char>;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int main() { return N::h() == sizeof(char) ? 0 : 1; }\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 5a. Dependent class template use inside template supplying all args, instantiated after paste.
    ControlCase {
        label: "tmpl_dep_class_all_args_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U = int> struct C;\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class X> struct Use { C<X, double> c; };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     N::Use<char> u;\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n\
                     template<class X> struct Use { C<X, double> c; };\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     namespace N { template<class T, class U = int> struct C; }\n\
                     N::Use<char> u;\n\
                     int main() { return u.c.v == sizeof(char) + sizeof(double) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 5b. Dependent variable template use inside template supplying all args, instantiated after paste.
    ControlCase {
        label: "tmpl_dep_var_all_args_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int v;\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     template<class X> int use_v() { return v<X, double>; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     namespace N { /*P*/ }\n\
                     int r = N::use_v<char>();\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> constexpr int v = sizeof(T) + sizeof(U);\n\
                     template<class X> int use_v() { return v<X, double>; }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     namespace N { template<class T, class U = int> extern const int v; }\n\
                     int r = N::use_v<char>();\n\
                     int main() { return r == sizeof(char) + sizeof(double) ? 0 : 1; }\n",
        target_name: "v",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 5c. Dependent function call inside template deducing all template params (remove-only).
    ControlCase {
        label: "tmpl_dep_fn_deduces_all_inst_after_paste",
        source: "namespace N {\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     template<class T, class U = int> int f(T, U);\n\
                     template<class X> int use_f(X x) { return f(x, 1.0); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::use_f('a');\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     template<class X> int use_f(X x) { return f(x, 1.0); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::use_f('a');\n\
                     int main() { return r == sizeof(char) + sizeof(double) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 6a. Friend class template-id supplying all args explicitly.
    ControlCase {
        label: "friend_class_tmpl_id_explicit_arg",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend struct N::C<char>; };\n\
                     namespace N { /*P*/ }\n",
        edited_template: "namespace N {\n\
                     template<class T> struct C {};\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     struct Host { friend struct N::C<char>; };\n\
                     namespace N { template<class T = int> struct C; }\n\
                     int main() { return 0; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 6b. Friend function template-id supplying all args explicitly (remove-only).
    ControlCase {
        label: "friend_fn_tmpl_id_explicit_arg",
        source: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     template<class T = int> int f();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend int N::f<char>(); };\n",
        edited_template: "namespace N {\n\
                     template<class T> int f() { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     struct Host { friend int N::f<char>(); };\n\
                     int main() { return N::f<char>() == sizeof(char) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 6c. Friend function template-id deducing `T` from parameter type (remove-only).
    ControlCase {
        label: "friend_fn_tmpl_id_deduced_from_param",
        source: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     template<class T = int> int f(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend int N::f<>(int); };\n",
        edited_template: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     struct Host { friend int N::f<>(int); };\n\
                     int main() { return N::f(0) == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 6d. Friend function template-id deducing `T` from return type ([temp.deduct.decl], remove-only).
    ControlCase {
        label: "friend_fn_tmpl_id_deduced_from_return",
        source: "namespace N {\n\
                     template<class T> T f() { return T{}; }\n\
                     template<class T = int> T f();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend int N::f<>(); };\n",
        edited_template: "namespace N {\n\
                     template<class T> T f() { return T{}; }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     struct Host { friend int N::f<>(); };\n\
                     int main() { return N::f<int>() == 0 ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
    },
    // 5d. Moving `constexpr` variable `r` (instantiating `use_m(S{})` with explicit `x.template m<char>()`)
    //     ahead of out-of-line default-supplying `S::m` (pairs with `tmpl_dep_member_constexpr_inst_before_default`).
    ControlCase {
        label: "tmpl_dep_member_constexpr_inst_explicit_arg",
        source: "namespace N {\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<char>(); }\n\
                     struct S { template<class T> constexpr int m() const { return sizeof(T); } };\n\
                     /*P*/\n\
                     constexpr int r = use_m(S{});\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "namespace N {\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<char>(); }\n\
                     struct S { template<class T> constexpr int m() const { return sizeof(T); } };\n\
                     constexpr int r = use_m(S{});\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int main() { return N::r == sizeof(char) ? 0 : 1; }\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 6e. Moving `C`'s default-bearing redecl to a paste point STILL strictly before `Host`
    //     (containing `friend struct N::C<>;`) certifies cleanly.
    ControlCase {
        label: "friend_class_tmpl_id_default_stays_before_host",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     /*P*/\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct Host { friend struct N::C<>; };\n",
        edited_template: "namespace N {\n\
                     template<class T> struct C {};\n\
                     template<class T = int> struct C;\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     struct Host { friend struct N::C<>; };\n\
                     int main() { return 0; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
    // 3g. Braced-init-list `{1, 2}` passed to `std::initializer_list<T>` DOES deduce `T = int`
    //     (`[temp.deduct.call]/1`); removing the default-bearing redeclaration certifies.
    ControlCase {
        label: "fn_tmpl_std_init_list_param_deduces",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     template<class T = double> int f(std::initializer_list<T>);\n\
                     template<class T> int f(std::initializer_list<T>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({1, 2});\n",
        edited_template: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     template<class T> int f(std::initializer_list<T>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f({1, 2});\n\
                     int main() { return r == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // 3h. Single non-template function `single(int)` IS deducible (`[temp.deduct.call]/6`);
    //     removing the default-bearing redeclaration certifies.
    ControlCase {
        label: "fn_tmpl_single_non_template_fn_arg_deduces",
        source: "namespace N {\n\
                     template<class T = double> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void single(int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r1 = N::f(N::single);\n\
                     int r2 = N::f(&N::single);\n",
        edited_template: "namespace N {\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void single(int) {}\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r1 = N::f(N::single);\n\
                     int r2 = N::f(&N::single);\n\
                     int main() { return (r1 == sizeof(int) && r2 == sizeof(int)) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
];

#[test]
fn wp4782_var_and_alias_template_defaults_refuse() {
    let scratch = Scratch::new();
    for case in VAR_TMPL_REFUSE.iter().chain(ALIAS_TMPL_REFUSE) {
        run_refuse_case(&scratch, case);
    }
}

#[test]
fn wp4782_fn_and_member_template_defaults_refuse() {
    let scratch = Scratch::new();
    for case in FN_TMPL_REFUSE.iter().chain(MEMBER_TMPL_REFUSE) {
        run_refuse_case(&scratch, case);
    }
}

#[test]
fn wp4782_inst_after_edit_and_friend_defaults_refuse() {
    let scratch = Scratch::new();
    for case in INST_AFTER_EDIT_REFUSE.iter().chain(FRIEND_REFUSE) {
        run_refuse_case(&scratch, case);
    }
}

#[test]
fn wp4782_controls_certify_and_run() {
    let scratch = Scratch::new();
    for case in WP4782_CONTROLS {
        run_control_case(&scratch, case);
    }
}

/// Measures `view_steps` for `k` moved declarations sharing a depth-`k`
/// recursive function-template (`use_class = false`) or class-template
/// (`use_class = true`) implicit instantiation closure, for both unplaced and
/// placed self-moves.
fn measure_moved_inst_steps(scratch: &Scratch, k: usize, use_class: bool, placed: bool) -> u64 {
    let mut src = String::from("namespace N {\n");
    if use_class {
        src.push_str(
            "template<int I> struct R { static constexpr int k = R<I - 1>::k + 1; };\n\
             template<> struct R<0> { static constexpr int k = 1; };\n",
        );
    } else {
        src.push_str(
            "template<int I> constexpr int f() { if constexpr (I <= 0) return 1; else return f<I - 1>() + 1; }\n",
        );
    }
    for i in 0..k {
        if use_class {
            let _ = writeln!(src, "constexpr int r{i} = R<{k}>::k;");
        } else {
            let _ = writeln!(src, "constexpr int r{i} = f<{k}>();");
        }
    }
    src.push_str("/*P0*/\n/*P1*/\nvoid g();\n}\nvoid N::g() {}\n");

    let tag = format!(
        "scale-{}-{}-k{k}",
        if use_class { "cls" } else { "fn" },
        if placed { "pl" } else { "un" }
    );
    let file = scratch.write(&format!("wp4782-{tag}.cpp"), &src);
    let mut steps = 0u64;
    parse_at_compat(&file, &src, 22, |fe, _, _| {
        let ast = fe.ast;
        let n_decl = ns(ast, &["N"]);
        let n_ns = NsRef::Real(n_decl);
        let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let mut moved = Vec::with_capacity(k);
        for i in 0..k {
            moved.push(nth_lex_member(ast, n_decl, &format!("r{i}"), 0));
        }
        let remove: Vec<_> = moved.iter().map(|&d| (n_ns, d)).collect();
        let add: Vec<_> = moved.iter().map(|&d| (n_ns, d)).collect();
        let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };
        let placements: Vec<_> = if placed {
            let p0 = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P0*/").unwrap()).unwrap());
            let p1 = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P1*/").unwrap()).unwrap());
            // Assign placements in reverse/alternating order to exercise sorting.
            moved.iter().enumerate().map(|(i, &d)| (d, if i % 2 == 0 { p1 } else { p0 })).collect()
        } else {
            Vec::new()
        };
        let session = if placed {
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &placements)
                .unwrap_or_else(|r| panic!("{tag}: with_placements {r:?}"))
        } else {
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf)
        };
        let _ = view_steps();
        assert!(
            respell_admissible(&session, def_id, 1, n_ns, false).is_ok(),
            "{tag}: self-move must certify"
        );
        steps = view_steps();
    });
    steps
}

/// Linear-cost scaling gate: moving `K` declarations that share a depth-`K`
/// recursive implicit specialization closure must scale linearly in `view_steps`
/// (`O(K + depth)`), not quadratically (`O(K * depth)`).
#[test]
fn wp4782_moved_implicit_inst_scales_linearly() {
    let scratch = Scratch::new();
    for (label, use_class, placed) in
        [("fn_unplaced", false, false), ("fn_placed", false, true), ("class_unplaced", true, false)]
    {
        let s50 = measure_moved_inst_steps(&scratch, 50, use_class, placed);
        let s100 = measure_moved_inst_steps(&scratch, 100, use_class, placed);
        let s200 = measure_moved_inst_steps(&scratch, 200, use_class, placed);
        assert!(s50 >= 50, "{label}: view_steps unexpectedly low for K=50: {s50}");
        // Linear growth doubles from K=100 -> K=200 (ratio ~2.0x; quadratic is ~4.0x)
        // and quadruples from K=50 -> K=200 (ratio ~4.0x; quadratic is ~16.0x).
        assert!(
            s200 * 10 <= s100 * 26,
            "{label}: non-linear view_steps from K=100 ({s100}) to K=200 ({s200})"
        );
        assert!(
            s200 * 10 <= s50 * 52,
            "{label}: non-linear view_steps from K=50 ({s50}) to K=200 ({s200})"
        );
    }
}

/// Soundness check for cross-declaration specialization memoization: when two
/// moved declarations share an implicit specialization `use_m(S{})` that
/// depends on a default supplied between `/*P0*/` and `/*P1*/`, placing one
/// moved declaration at `/*P1*/` (valid) and the other at `/*P0*/` (invalid)
/// must refuse regardless of declaration order.
#[test]
fn wp4782_moved_inst_memo_respects_earliest_placement() {
    let scratch = Scratch::new();
    let src = "\
namespace N {
template<class X> constexpr int use_m(X x) { return x.template m<>(); }
struct S { template<class T> constexpr int m() const; };
/*P0*/
template<class T = int> constexpr int S::m() const { return sizeof(T); }
/*P1*/
constexpr int r_first = use_m(S{});
constexpr int r_second = use_m(S{});
void g();
}
void N::g() {}
";
    let orig_runnable = format!(
        "{src}int main() {{ return (N::r_first == sizeof(int) && N::r_second == sizeof(int)) ? 0 : 1; }}\n"
    );
    let bad_edited = "\
namespace N {
template<class X> constexpr int use_m(X x) { return x.template m<>(); }
struct S { template<class T> constexpr int m() const; };
constexpr int r_second = use_m(S{});
template<class T = int> constexpr int S::m() const { return sizeof(T); }
constexpr int r_first = use_m(S{});
void g();
}
void N::g() {}
";
    for compat in [19, 22] {
        clang_compile_and_run(&scratch, "memo_earliest_orig", &orig_runnable, compat);
        clang_must_reject(&scratch, "memo_earliest_bad", bad_edited, compat);
    }
    let file = scratch.write("wp4782-memo-earliest.cpp", src);
    parse_at_compat(&file, src, 22, |fe, _, _| {
        let ast = fe.ast;
        let n_decl = ns(ast, &["N"]);
        let n_ns = NsRef::Real(n_decl);
        let r_first = nth_lex_member(ast, n_decl, "r_first", 0);
        let r_second = nth_lex_member(ast, n_decl, "r_second", 0);
        let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let p0 =
            fe.sm.loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P0*/").unwrap()).unwrap());
        let p1 =
            fe.sm.loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P1*/").unwrap()).unwrap());
        let remove = [(n_ns, r_first), (n_ns, r_second)];
        let add = [(n_ns, r_first), (n_ns, r_second)];
        let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };

        // Earlier-declared `r_first` at valid `p1`, later-declared `r_second` at invalid `p0`: must refuse.
        let mixed_places = [(r_first, p1), (r_second, p0)];
        let s_mixed =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &mixed_places)
                .unwrap();
        assert_all_forms_refuse(&s_mixed, def_id, n_ns, "memo_earliest_r1_p1_r2_p0");

        // Control: both at valid `p1` (after default-supplying `S::m`): must certify.
        let valid_places = [(r_first, p1), (r_second, p1)];
        let s_valid =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &valid_places)
                .unwrap();
        assert!(
            respell_admissible(&s_valid, def_id, 1, n_ns, false).is_ok(),
            "memo_earliest both at p1 must certify"
        );
    });
}

// =========================================================================
// 7. §6 Attack Table (docs/design/wp-4782-deduced-parameters.md):
//    Rules R (O + V), N (fn_name_census), S (unresolved syntactic deduction),
//    and context-free moved-instantiation walk.
// =========================================================================

const ATTACK_TABLE_REFUSE: &[RefuseCase] = &[
    // A4: block-scope using-declarations make `h` an overload set inside `k()`.
    RefuseCase {
        label: "attack_a4_block_scope_using_overload",
        source: "namespace M { void h(double) {} }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     int k() { using N::h; using M::h; return f(h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace M { void h(double) {} }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     int k() { using N::h; using M::h; return f(h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // A5: `x.template m<>(h)` in `use_m` with overloaded `h`, `r` moved earlier (placed & unplaced).
    RefuseCase {
        label: "attack_a5_moved_inst_overload_arg",
        source: "namespace N {\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<>(h); }\n\
                     struct S { template<class T> constexpr int m(void (*)(T)) const; };\n\
                     /*P*/\n\
                     template<class T = int> constexpr int S::m(void (*)(T)) const { return sizeof(T); }\n\
                     constexpr int r = use_m(S{});\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     template<class X> constexpr int use_m(X x) { return x.template m<>(h); }\n\
                     struct S { template<class T> constexpr int m(void (*)(T)) const; };\n\
                     constexpr int r = use_m(S{});\n\
                     template<class T = int> constexpr int S::m(void (*)(T)) const { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // A7: `P(S, const T (&)[2])`, `f({{}, {}})` — empty-list elements deduce nothing.
    RefuseCase {
        label: "attack_a7_array_of_empty_braced_lists",
        source: "namespace N {\n\
                     struct S {};\n\
                     template<class T = S> int f(const T (&)[2]);\n\
                     template<class T> int f(const T (&)[2]) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        edited: "namespace N {\n\
                     struct S {};\n\
                     template<class T> int f(const T (&)[2]) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // B1: `P(S, const T&)`, `S s;`, `f({s})` — braces lost in reference list-init.
    RefuseCase {
        label: "attack_b1_lost_braces_ref_binding",
        source: "namespace N {\n\
                     struct S { int a; };\n\
                     S s{1};\n\
                     template<class T = S> int f(const T&);\n\
                     template<class T> int f(const T&) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::s});\n",
        edited: "namespace N {\n\
                     struct S { int a; };\n\
                     S s{1};\n\
                     template<class T> int f(const T&) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::s});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // B2: `struct S { int a; }; S mk();`, `P(S, T)`, `f({mk()})` — braces lost in prvalue list-init.
    RefuseCase {
        label: "attack_b2_lost_braces_prvalue",
        source: "namespace N {\n\
                     struct S { int a; };\n\
                     inline S mk() { return S{1}; }\n\
                     template<class T = S> int f(T);\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::mk()});\n",
        edited: "namespace N {\n\
                     struct S { int a; };\n\
                     inline S mk() { return S{1}; }\n\
                     template<class T> int f(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::mk()});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // P1: template parameter pack before defaulted parameter `U = int`; `<int, long>` all go to `Ts...`.
    RefuseCase {
        label: "attack_p1_pack_before_defaulted_param",
        source: "namespace N {\n\
                     template<class... Ts, class U = int> int f(Ts...);\n\
                     template<class... Ts, class U> int f(Ts...) { return sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<int, long>(1, 2L);\n",
        edited: "namespace N {\n\
                     template<class... Ts, class U> int f(Ts...) { return sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f<int, long>(1, 2L);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // C1: constructor template with default on out-of-line definition; `S s(1);` moved earlier.
    RefuseCase {
        label: "attack_c1_ctor_template_ool_default",
        source: "namespace N {\n\
                     struct S { template<class T> S(int); };\n\
                     /*P*/\n\
                     template<class T = int> S::S(int) {}\n\
                     S s(1);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { template<class T> S(int); };\n\
                     S s(1);\n\
                     template<class T = int> S::S(int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "s",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // C2: CTAD `B b({})` relies on class template default `T = int`.
    RefuseCase {
        label: "attack_c2_ctad_braced_empty_arg",
        source: "namespace N {\n\
                     template<class T = int> struct B;\n\
                     template<class T> struct B { B(T) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::B b({});\n",
        edited: "namespace N {\n\
                     template<class T> struct B { B(T) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::B b({});\n",
        target_name: "B",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // N4 (R part): bare function template `tf` passed to `P(int, void (*)(T))`.
    RefuseCase {
        label: "attack_n4_bare_fn_template_arg",
        source: "namespace N {\n\
                     template<class U> void tf(U) {}\n\
                     template<class T = int> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::tf);\n",
        edited: "namespace N {\n\
                     template<class U> void tf(U) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::tf);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // N8 (R part): `std::initializer_list<void (*)(T)>` with overloaded `h` elements `{h, h}`.
    RefuseCase {
        label: "attack_n8_init_list_overloaded_fn_elements",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     template<class T = int> int f(std::initializer_list<void (*)(T)>);\n\
                     template<class T> int f(std::initializer_list<void (*)(T)>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::h, N::h});\n",
        edited: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     template<class T> int f(std::initializer_list<void (*)(T)>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::h, N::h});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // L1 (R part): nested `std::initializer_list<std::initializer_list<T>>` with `{{}, {}}`.
    RefuseCase {
        label: "attack_l1_nested_init_list_empty_inner",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct S {};\n\
                     template<class T = S> int f(std::initializer_list<std::initializer_list<T>>);\n\
                     template<class T> int f(std::initializer_list<std::initializer_list<T>>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        edited: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct S {};\n\
                     template<class T> int f(std::initializer_list<std::initializer_list<T>>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // L2: `const T (&)[N]` with `f({{}, {}})` — `N` deduced, `T` not deduced (relies on `T = S`).
    RefuseCase {
        label: "attack_l2_array_bound_deduced_elem_not",
        source: "namespace N {\n\
                     struct S {};\n\
                     template<class T = S, unsigned long N> int f(const T (&)[N]);\n\
                     template<class T, unsigned long N> int f(const T (&)[N]) { return int(N); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        edited: "namespace N {\n\
                     struct S {};\n\
                     template<class T, unsigned long N> int f(const T (&)[N]) { return int(N); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{}, {}});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // D1 (R part): `template<class T, class U = T> int f(T, U);` called as `f(1, {})`.
    RefuseCase {
        label: "attack_d1_sibling_default_braced_empty",
        source: "namespace N {\n\
                     template<class T, class U = T> int f(T, U);\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, {});\n",
        edited: "namespace N {\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, {});\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
    },
    // M2: moved use `k()` meets pre-existing overload `h(double)`, defaults untouched (placed & unplaced, R4 "O and not V").
    RefuseCase {
        label: "attack_m2_moved_use_meets_preexisting_overload",
        source: "namespace N {\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void h(int) {}\n\
                     int k() { return f(h); }\n\
                     void h(double) {}\n\
                     /*P*/\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void h(int) {}\n\
                     void h(double) {}\n\
                     int k() { return f(h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "k",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // S3: resolved member call `x.m({a})` on overloaded member template with out-of-line default (R5: rules R, not S).
    RefuseCase {
        label: "attack_s3_resolved_overloaded_member_lost_braces",
        source: "namespace N {\n\
                     struct A {};\n\
                     struct S {\n\
                       template<class T> int m(const T&) const;\n\
                       int m(int, int) const { return 1; }\n\
                     };\n\
                     /*P*/\n\
                     template<class T = A> int S::m(const T&) const { return 0; }\n\
                     int k(S x, A a) { return x.m({a}); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct A {};\n\
                     struct S {\n\
                       template<class T> int m(const T&) const;\n\
                       int m(int, int) const { return 1; }\n\
                     };\n\
                     int k(S x, A a) { return x.m({a}); }\n\
                     template<class T = A> int S::m(const T&) const { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "k",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Instantiated non-template hidden friends (`h(X<int>)`, `h(X<long>)`) from one
    // class-template pattern must not collapse in `fn_name_census`: moving `r = f(h)`
    // after `void h(X<long>);` turns `h` into an overload set (placed & unplaced).
    RefuseCase {
        label: "attack_instantiated_hidden_friend_overload_moved",
        source: "namespace N {\n\
                     template<class U> struct X { friend void h(X) {} };\n\
                     inline X<int> xi;\n\
                     inline X<long> xl;\n\
                     void h(X<int>);\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     int r = f(h);\n\
                     void h(X<long>);\n\
                     /*P*/\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class U> struct X { friend void h(X) {} };\n\
                     inline X<int> xi;\n\
                     inline X<long> xl;\n\
                     void h(X<int>);\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void h(X<long>);\n\
                     int r = f(h);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "r",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
    // Placement `operator new` template whose defaulted `T = long` is needed because
    // placement argument `h` is an overload set: moving `p = new (h) int` ahead of
    // the default-supplying redeclaration refuses (placed & unplaced).
    RefuseCase {
        label: "attack_placement_operator_new_template_default_moved",
        source: "using size_t = decltype(sizeof(0));\n\
                     void h(long) {}\n\
                     void h(int) {}\n\
                     template<class T> void* operator new(size_t n, void (*)(T));\n\
                     namespace N { /*P*/ }\n\
                     template<class T = long> void* operator new(size_t n, void (*)(T));\n\
                     template<class T> void* operator new(size_t n, void (*)(T)) { return ::operator new(n); }\n\
                     namespace N {\n\
                     int* p = new (h) int;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "using size_t = decltype(sizeof(0));\n\
                     void h(long) {}\n\
                     void h(int) {}\n\
                     template<class T> void* operator new(size_t n, void (*)(T));\n\
                     namespace N { int* p = new (h) int; }\n\
                     template<class T = long> void* operator new(size_t n, void (*)(T));\n\
                     template<class T> void* operator new(size_t n, void (*)(T)) { return ::operator new(n); }\n\
                     namespace N { void g(); }\n\
                     void N::g() {}\n",
        target_name: "p",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
    },
];

const ATTACK_TABLE_OVER_REFUSAL: &[OverRefusalCase] = &[
    // B4: deduced type (`int`) equals the written default (`int`); O fails.
    OverRefusalCase {
        label: "attack_b4_deduced_equals_default",
        source: "namespace N {\n\
                     template<class T = int> int f(T);\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(0);\n",
        edited: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(0);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N1: other `h` exists in `namespace M` (reachable by ADL only); census["h"] == Many.
    OverRefusalCase {
        label: "attack_n1_adl_only_other_overload",
        source: "namespace M { struct X {}; void h(X) {} }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        edited: "namespace M { struct X {}; void h(X) {} }\n\
                     namespace N {\n\
                     void h(int) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N2: hidden friend `h(X)` in `struct X`; census["h"] == Many.
    OverRefusalCase {
        label: "attack_n2_hidden_friend_other_overload",
        source: "namespace N {\n\
                     struct X { friend void h(X) {} };\n\
                     void h(int) {}\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        edited: "namespace N {\n\
                     struct X { friend void h(X) {} };\n\
                     void h(int) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::h);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N4 (R* part): specialization `tf<int>` is never stable by rule N.
    OverRefusalCase {
        label: "attack_n4_explicit_fn_template_id_arg",
        source: "namespace N {\n\
                     template<class U> void tf(U) {}\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::tf<int>);\n",
        edited: "namespace N {\n\
                     template<class U> void tf(U) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(N::tf<int>);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N5 (R* part): overloaded `&S::m` with `void (T::*)()`.
    OverRefusalCase {
        label: "attack_n5_overloaded_member_ptr",
        source: "namespace N {\n\
                     struct S { void m() {} void m(int) {} };\n\
                     template<class T = S> int f(void (T::*)());\n\
                     template<class T> int f(void (T::*)()) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::S::m);\n",
        edited: "namespace N {\n\
                     struct S { void m() {} void m(int) {} };\n\
                     template<class T> int f(void (T::*)()) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::S::m);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // D1 (R* part): `template<class T, class U = T> int f(T, U);` called as `f(1, 2)` (`A[1] == A[0]`).
    OverRefusalCase {
        label: "attack_d1_sibling_default_equal_deduced",
        source: "namespace N {\n\
                     template<class T, class U = T> int f(T, U);\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, 2);\n",
        edited: "namespace N {\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, 2);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // D2: closure-typed default `decltype([] {})` (O-a rejects closure types).
    OverRefusalCase {
        label: "attack_d2_closure_typed_default",
        source: "namespace N {\n\
                     template<class T = decltype([] {})> int f(T);\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(0);\n",
        edited: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(0);\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // S1: uninstantiated dependent call `f(X::h)` — dependent name adds nothing under S3.
    OverRefusalCase {
        label: "attack_s1_uninstantiated_dependent_name_arg",
        source: "namespace N {\n\
                     template<class T = int> int f(T);\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     template<class X> int gg() { return f(X::h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     template<class X> int gg() { return f(X::h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
];

const ATTACK_TABLE_CONTROLS: &[ControlCase] = &[
    // B3: `P(long, T)`, `f(0)` — O holds (`int != long`), V holds.
    ControlCase {
        label: "attack_b3_deduced_differs_from_default",
        source: "namespace N {\n\
                     template<class T = long> int f(T);\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(0);\n",
        edited_template: "namespace N {\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f(0);\n\
                     int main() { return r == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // C2 control: CTAD `B b(1)` deduces `int != long`.
    ControlCase {
        label: "attack_c2_ctad_deduced_differs_from_default",
        source: "namespace N {\n\
                     template<class T = long> struct B;\n\
                     template<class T> struct B { T v; B(T x) : v(x) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     N::B b(1);\n",
        edited_template: "namespace N {\n\
                     template<class T> struct B { T v; B(T x) : v(x) {} };\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     N::B b(1);\n\
                     int main() { return (sizeof(b.v) == sizeof(int) && b.v == 1) ? 0 : 1; }\n",
        target_name: "B",
        target_nth: 0,
        add_to_ns: None,
    },
    // N3: unique non-template `only(int)` with both `f(only)` and `f(&only)`.
    ControlCase {
        label: "attack_n3_unique_fn_both_forms",
        source: "namespace N {\n\
                     void only(int) {}\n\
                     template<class T = long> int f(void (*)(T));\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r1 = N::f(N::only);\n\
                     int r2 = N::f(&N::only);\n",
        edited_template: "namespace N {\n\
                     void only(int) {}\n\
                     template<class T> int f(void (*)(T)) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r1 = N::f(N::only);\n\
                     int r2 = N::f(&N::only);\n\
                     int main() { return (r1 == sizeof(int) && r2 == sizeof(int)) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N5 control: single `S::m` across the TU with default `D = S2`.
    ControlCase {
        label: "attack_n5_single_member_ptr_ok",
        source: "namespace N {\n\
                     struct S { void only_m() {} };\n\
                     struct S2 {};\n\
                     template<class T = S2> int f(void (T::*)());\n\
                     template<class T> int f(void (T::*)()) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(&N::S::only_m);\n",
        edited_template: "namespace N {\n\
                     struct S { void only_m() {} };\n\
                     struct S2 {};\n\
                     template<class T> int f(void (T::*)()) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f(&N::S::only_m);\n\
                     int main() { return r == sizeof(N::S) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N6: generic lambda `f([](auto x) { return x; })` with `P(int, T)`.
    ControlCase {
        label: "attack_n6_generic_lambda_arg",
        source: "namespace N {\n\
                     template<class T = int> int f(T);\n\
                     template<class T> int f(T) { return 7; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f([](auto x) { return x; });\n",
        edited_template: "namespace N {\n\
                     template<class T> int f(T) { return 7; }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f([](auto x) { return x; });\n\
                     int main() { return r == 7 ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N7: `using enum E; return f(h);` where `h` is an enumerator despite `void h(int)`.
    ControlCase {
        label: "attack_n7_enumerator_not_fn_name",
        source: "namespace N {\n\
                     enum class E { h };\n\
                     void h(int) {}\n\
                     template<class T = long> int f(T);\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     int k() { using enum E; return f(h); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "namespace N {\n\
                     enum class E { h };\n\
                     void h(int) {}\n\
                     template<class T> int f(T) { return sizeof(T); }\n\
                     int k() { using enum E; return f(h); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int main() { return N::k() == sizeof(N::E) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // N8 control: `std::initializer_list<void (*)(T)>` with unique `only` elements `{only, only}`.
    ControlCase {
        label: "attack_n8_init_list_unique_fn_elements",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     void only(int) {}\n\
                     template<class T = long> int f(std::initializer_list<void (*)(T)>);\n\
                     template<class T> int f(std::initializer_list<void (*)(T)>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({N::only, N::only});\n",
        edited_template: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     void only(int) {}\n\
                     template<class T> int f(std::initializer_list<void (*)(T)>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f({N::only, N::only});\n\
                     int main() { return r == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // L1 control: nested `std::initializer_list<std::initializer_list<T>>` with `{{1, 2}, {3}}`.
    ControlCase {
        label: "attack_l1_nested_init_list_deduces",
        source: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct S {};\n\
                     template<class T = S> int f(std::initializer_list<std::initializer_list<T>>);\n\
                     template<class T> int f(std::initializer_list<std::initializer_list<T>>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f({{1, 2}, {3}});\n",
        edited_template: "namespace std {\n\
                     template<class E> class initializer_list {\n\
                       const E* b; decltype(sizeof(0)) n;\n\
                       constexpr initializer_list(const E* p, decltype(sizeof(0)) s) noexcept : b(p), n(s) {}\n\
                     public:\n\
                       constexpr initializer_list() noexcept : b(nullptr), n(0) {}\n\
                       constexpr decltype(sizeof(0)) size() const noexcept { return n; }\n\
                       constexpr const E* begin() const noexcept { return b; }\n\
                       constexpr const E* end() const noexcept { return b + n; }\n\
                     };\n\
                     }\n\
                     namespace N {\n\
                     struct S {};\n\
                     template<class T> int f(std::initializer_list<std::initializer_list<T>>) { return sizeof(T); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f({{1, 2}, {3}});\n\
                     int main() { return r == sizeof(int) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // D1 control: `template<class T, class U = T> int f(T, U);` called as `f(1, 2.5)` (O-b holds: `double != int`).
    ControlCase {
        label: "attack_d1_sibling_default_distinct_deduced",
        source: "namespace N {\n\
                     template<class T, class U = T> int f(T, U);\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int r = N::f(1, 2.5);\n",
        edited_template: "namespace N {\n\
                     template<class T, class U> int f(T, U) { return sizeof(T) + sizeof(U); }\n\
                     void g();\n\
                     }\n\
                     /*G*/\n\
                     int r = N::f(1, 2.5);\n\
                     int main() { return r == sizeof(int) + sizeof(double) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 0,
        add_to_ns: None,
    },
    // Allocation-function control: moving a declaration using plain `new int(40)` and a
    // deduced placement `operator new` (`T = int != long` via unique `only(int)`) certifies.
    ControlCase {
        label: "attack_new_plain_and_deduced_placement_ok",
        source: "using size_t = decltype(sizeof(0));\n\
                     void only(int) {}\n\
                     template<class T = long> void* operator new(size_t n, void (*)(T)) { return ::operator new(n); }\n\
                     namespace N { /*P*/ }\n\
                     namespace N {\n\
                     int run() { int* a = new int(40); int* b = new (only) int(2); int s = *a + *b; delete a; delete b; return s; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited_template: "using size_t = decltype(sizeof(0));\n\
                     void only(int) {}\n\
                     template<class T = long> void* operator new(size_t n, void (*)(T)) { return ::operator new(n); }\n\
                     namespace N {\n\
                     int run() { int* a = new int(40); int* b = new (only) int(2); int s = *a + *b; delete a; delete b; return s; }\n\
                     }\n\
                     namespace N { void g(); }\n\
                     /*G*/\n\
                     int main() { return N::run() == 42 ? 0 : 1; }\n",
        target_name: "run",
        target_nth: 0,
        add_to_ns: Some("N"),
    },
];

#[test]
fn wp4782_attack_table_refusals() {
    let scratch = Scratch::new();
    for case in ATTACK_TABLE_REFUSE {
        run_refuse_case(&scratch, case);
    }
}

#[test]
fn wp4782_attack_table_known_over_refusals() {
    let scratch = Scratch::new();
    for case in ATTACK_TABLE_OVER_REFUSAL {
        run_over_refusal_case(&scratch, case);
    }
}

#[test]
fn wp4782_attack_table_controls_certify_and_run() {
    let scratch = Scratch::new();
    for case in ATTACK_TABLE_CONTROLS {
        run_control_case(&scratch, case);
    }
}

/// §6 Attack A6: E1 removes default-bearing `f` AND moves a second `h(double)`
/// from `M` into `N` (before `r = f(h)`). Even though O holds (`int != long`),
/// V fails by rule N (`census["h"] == Many`), so kiln refuses (placed & unplaced)
/// and clang 19/22 rejects the edited program.
#[test]
fn wp4782_attack_a6_moved_overload_into_n_refuses() {
    let scratch = Scratch::new();
    let src = "\
namespace M { void h(double) {} }
namespace N {
void h(int) {}
/*P*/
template<class T = long> int f(void (*)(T));
template<class T> int f(void (*)(T)) { return sizeof(T); }
int r = f(h);
void g();
}
void N::g() {}
";
    let orig_runnable = format!("{src}int main() {{ return N::r == sizeof(int) ? 0 : 1; }}\n");
    let edited = "\
namespace N {
void h(int) {}
void h(double) {}
template<class T> int f(void (*)(T)) { return sizeof(T); }
int r = f(h);
void g();
}
void N::g() {}
";
    let file = scratch.write("wp4782-attack-a6.cpp", src);
    for compat in [19, 22] {
        clang_compile_and_run(&scratch, "attack-a6-orig", &orig_runnable, compat);
        clang_must_reject(&scratch, "attack-a6-edited", edited, compat);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let m_decl = ns(ast, &["M"]);
            let n_ns = NsRef::Real(n_decl);
            let m_ns = NsRef::Real(m_decl);
            let f0 = nth_lex_member(ast, n_decl, "f", 0);
            let mh = nth_lex_member(ast, m_decl, "h", 0);
            let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove = [(n_ns, f0), (m_ns, mh)];
            let add = [(n_ns, mh)];
            let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };

            let p = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P*/").unwrap()).unwrap());
            let places = [(mh, p)];
            let s_placed =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert_all_forms_refuse(
                &s_placed,
                def_id,
                n_ns,
                &format!("attack_a6 placed c{compat}"),
            );

            let s_unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert_all_forms_refuse(
                &s_unplaced,
                def_id,
                n_ns,
                &format!("attack_a6 unplaced c{compat}"),
            );
        });
    }
}

/// §6 Attack M1: two moved users in different namespaces (`N1`, `N2`) sharing
/// the same implicit specialization produce the identical verdict under both
/// orders of `cf.add` (`[u1, u2]` vs `[u2, u1]`), confirming the moved-inst
/// classification and memoization are context-free.
#[test]
fn wp4782_attack_m1_context_free_moved_inst_order_independent() {
    let scratch = Scratch::new();
    // Refuse pair: `use_f` calls `f(h)` where `h` has two overloads in the TU
    // (`N1::h(int)` and `N2::h(double)`). Moving `u1` (in `N1`) and `u2` (in `N2`)
    // must refuse regardless of `cf.add` order.
    let src = "\
namespace N {
template<class T = long> int f(void (*)(T));
template<class T> int f(void (*)(T)) { return sizeof(T); }
void h(int) {}
template<class X> int use_f(X) { return f(h); }
void g();
}
void N::g() {}
namespace N1 {
/*P1*/
int u1() { return N::use_f(0); }
}
namespace N2 {
void h(double) {}
/*P2*/
int u2() { return N::use_f(0); }
}
";
    let orig_runnable = format!(
        "{src}int main() {{ return (N1::u1() == sizeof(int) && N2::u2() == sizeof(int)) ? 0 : 1; }}\n"
    );
    let file = scratch.write("wp4782-attack-m1.cpp", src);
    for compat in [19, 22] {
        clang_compile_and_run(&scratch, "attack-m1-orig", &orig_runnable, compat);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let first_decl = ns(ast, &["N1"]);
            let second_decl = ns(ast, &["N2"]);
            let n_ns = NsRef::Real(n_decl);
            let first_ns = NsRef::Real(first_decl);
            let second_ns = NsRef::Real(second_decl);
            let u1 = nth_lex_member(ast, first_decl, "u1", 0);
            let u2 = nth_lex_member(ast, second_decl, "u2", 0);
            let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let p1 = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P1*/").unwrap()).unwrap());
            let p2 = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P2*/").unwrap()).unwrap());

            let remove = [(first_ns, u1), (second_ns, u2)];
            let add_12 = [(first_ns, u1), (second_ns, u2)];
            let add_21 = [(second_ns, u2), (first_ns, u1)];
            let places_12 = [(u1, p1), (u2, p2)];
            let places_21 = [(u2, p2), (u1, p1)];

            let cf_12 =
                NsCounterfactual { remove: &remove, add: &add_12, ..NsCounterfactual::NONE };
            let cf_21 =
                NsCounterfactual { remove: &remove, add: &add_21, ..NsCounterfactual::NONE };

            let s12_pl = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_12,
                &places_12,
            )
            .unwrap();
            let s21_pl = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_21,
                &places_21,
            )
            .unwrap();
            let v12_pl = respell_admissible(&s12_pl, def_id, 1, n_ns, false).is_ok();
            let v21_pl = respell_admissible(&s21_pl, def_id, 1, n_ns, false).is_ok();
            assert_eq!(
                v12_pl, v21_pl,
                "M1 placed verdict must match in both add orders (c{compat})"
            );
            assert!(!v12_pl, "M1 placed must refuse (O and not V under ctx.moved, c{compat})");

            let s12_un = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_12);
            let s21_un = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_21);
            let v12_un = respell_admissible(&s12_un, def_id, 1, n_ns, false).is_ok();
            let v21_un = respell_admissible(&s21_un, def_id, 1, n_ns, false).is_ok();
            assert_eq!(
                v12_un, v21_un,
                "M1 unplaced verdict must match in both add orders (c{compat})"
            );
            assert!(!v12_un, "M1 unplaced must refuse (O and not V under ctx.moved, c{compat})");
        });
    }
}

/// §6 Attack S2: `template<class X> int gg(X x) { return f({x}); }`, `gg(0)`.
/// Asserts that in the template pattern `gg`, the unconverted argument to `f({x})`
/// is represented as `ExprKind::InitListExpr`, and that removing `f`'s default
/// `T = int` is rejected by clang 19/22 and refused by kiln.
#[test]
fn wp4782_attack_s2_dependent_braced_arg_is_init_list_and_refuses() {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::ids::ExprId;

    let scratch = Scratch::new();
    let src = "\
namespace N {
template<class T = int> int f(T);
template<class T> int f(T) { return sizeof(T); }
template<class X> int gg(X x) { return f({x}); }
void g();
}
void N::g() {}
int r = N::gg(0);
";
    let orig_runnable = format!("{src}int main() {{ return r == sizeof(int) ? 0 : 1; }}\n");
    let edited = "\
namespace N {
template<class T> int f(T) { return sizeof(T); }
template<class X> int gg(X x) { return f({x}); }
void g();
}
void N::g() {}
int r = N::gg(0);
";
    let file = scratch.write("wp4782-attack-s2.cpp", src);
    for compat in [19, 22] {
        clang_compile_and_run(&scratch, "attack-s2-orig", &orig_runnable, compat);
        clang_must_reject(&scratch, "attack-s2-edited", edited, compat);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let f0 = nth_lex_member(ast, n_decl, "f", 0);
            let gg_tmpl = nth_lex_member(ast, n_decl, "gg", 0);
            let gg_pat = ast.template_info(gg_tmpl).and_then(|i| i.pattern).expect("gg pattern");
            let gg_body = ast.decls.function(gg_pat).and_then(|f| f.body).expect("gg body");

            // Pin the invariant of §4: inside the pattern `gg`, the call `f({x})`
            // keeps `{x}` as an unconverted `ExprKind::InitListExpr`.
            let mut saw_init_list_arg = false;
            for s in ast.lists.iter::<kiln_ast::ids::StmtId>(ast.stmts.compound_body(gg_body)) {
                if let Some(ret_expr) = ast.stmts.return_value(s)
                    && ast.exprs.get(ret_expr).kind() == ExprKind::CallExpr
                {
                    let args: Vec<ExprId> =
                        ast.lists.iter::<ExprId>(ast.exprs.call_args(ret_expr)).collect();
                    assert_eq!(args.len(), 1, "expected 1 argument in pattern f({{x}})");
                    assert_eq!(
                        ast.exprs.get(args[0]).kind(),
                        ExprKind::InitListExpr,
                        "pattern argument {{x}} must remain InitListExpr"
                    );
                    saw_init_list_arg = true;
                }
            }
            assert!(saw_init_list_arg, "did not find return f({{x}}) call in pattern gg");

            let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove = [(n_ns, f0)];
            let cf = NsCounterfactual { remove: &remove, ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert_all_forms_refuse(&session, def_id, n_ns, &format!("attack_s2 c{compat}"));
        });
    }
}

/// Rules S1 on uninstantiated dependent calls: `const T (&)[N]` with `{{}, {}}`
/// deduces `N` (from the list length) but NOT `T` (from empty elements `{}`),
/// while `std::initializer_list<std::initializer_list<T>>` with `{{x}}` deduces
/// `T` recursively from the non-empty inner element `x`.
#[test]
fn wp4782_rules_s1_uninstantiated_list_and_array_deduction() {
    let scratch = Scratch::new();
    // Uninstantiated pattern: `f({{}, {}}, x)` deduces `N` and `U`, NOT `T = S` -> refuses.
    let refuse_src = "\
namespace N {
struct S {};
template<class T = S, unsigned long N, class U> int f(const T (&)[N], U);
template<class T, unsigned long N, class U> int f(const T (&)[N], U) { return int(N); }
template<class X> int gg(X x) { return f({{}, {}}, x); }
void g();
}
void N::g() {}
";
    let file_r = scratch.write("wp4782-s1-array-refuse.cpp", refuse_src);
    parse_at_compat(&file_r, refuse_src, 22, |fe, _, _| {
        let ast = fe.ast;
        let n_decl = ns(ast, &["N"]);
        let n_ns = NsRef::Real(n_decl);
        let f0 = nth_lex_member(ast, n_decl, "f", 0);
        let def_id = row(fe, refuse_src.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let remove = [(n_ns, f0)];
        let cf = NsCounterfactual { remove: &remove, ..NsCounterfactual::NONE };
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        assert_all_forms_refuse(&session, def_id, n_ns, "rules_s1_array_empty_elems");
    });

    // Uninstantiated pattern: `f({{}, {}}, x)` where default is on `N = 2` (NOT `T`):
    // `N` IS deduced by the array length 2 under S1 -> certifies when `N = 2` is removed!
    let ok_bound_src = "\
namespace N {
template<class T, unsigned long N = 2> int f(const T (&)[N]);
template<class T, unsigned long N> int f(const T (&)[N]) { return int(N); }
template<class X> int gg(X x) { return f({x, x}); }
void g();
}
void N::g() {}
";
    let file_ok = scratch.write("wp4782-s1-array-bound-ok.cpp", ok_bound_src);
    parse_at_compat(&file_ok, ok_bound_src, 22, |fe, _, _| {
        let ast = fe.ast;
        let n_decl = ns(ast, &["N"]);
        let n_ns = NsRef::Real(n_decl);
        let f0 = nth_lex_member(ast, n_decl, "f", 0);
        let def_id = row(fe, ok_bound_src.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let remove = [(n_ns, f0)];
        let cf = NsCounterfactual { remove: &remove, ..NsCounterfactual::NONE };
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        assert!(
            respell_admissible(&session, def_id, 1, n_ns, false).is_ok(),
            "rules_s1 array length deduces N and elements deduce T"
        );
    });
}

/// Mirror of M2 (R4): when `r = f(h)` originally took its default `T = int`
/// because `h` was an overload set `{h(long), h(int)}`, moving `r` ahead of
/// `h(int)` makes `h` a single function so `T` is now deduced as `long`
/// (silently flipping runtime value `sizeof(int)` -> `sizeof(long)`). Under
/// R4, `!V && ctx.moved` refuses regardless of whether O held (placed &
/// unplaced).
#[test]
fn wp4782_moved_use_loses_overload_silent_behavior_change_refuses() {
    let scratch = Scratch::new();
    let src = "\
namespace N {
template<class T = int> int f(void (*)(T)) { return sizeof(T); }
void h(long) {}
/*P*/
void h(int) {}
int r = f(h);
void g();
}
void N::g() {}
";
    let orig_runnable = format!("{src}int main() {{ return N::r == sizeof(int) ? 0 : 1; }}\n");
    let edited_flipped = "\
namespace N {
template<class T = int> int f(void (*)(T)) { return sizeof(T); }
void h(long) {}
int r = f(h);
void h(int) {}
void g();
}
void N::g() {}
int main() { return (N::r == sizeof(long) && sizeof(long) != sizeof(int)) ? 0 : 1; }
";
    let file = scratch.write("wp4782-m2-mirror.cpp", src);
    for compat in [19, 22] {
        clang_compile_and_run(&scratch, "m2-mirror-orig", &orig_runnable, compat);
        clang_compile_and_run(&scratch, "m2-mirror-flipped", edited_flipped, compat);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let r_decl = nth_lex_member(ast, n_decl, "r", 0);
            let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove = [(n_ns, r_decl)];
            let add = [(n_ns, r_decl)];
            let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };

            let p = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find("/*P*/").unwrap()).unwrap());
            let places = [(r_decl, p)];
            let s_placed =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert_all_forms_refuse(
                &s_placed,
                def_id,
                n_ns,
                &format!("m2_mirror placed c{compat}"),
            );

            let s_unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert_all_forms_refuse(
                &s_unplaced,
                def_id,
                n_ns,
                &format!("m2_mirror unplaced c{compat}"),
            );
        });
    }
}
