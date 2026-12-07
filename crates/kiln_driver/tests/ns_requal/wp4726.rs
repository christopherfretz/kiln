//! WP-4726: counterfactual precision for namespace function declarators,
//! `RequalSession::with_placements` inside included headers and at the first
//! byte of namespace members, and whole-TU refusal of conflicting late
//! additions.

use std::ops::Range;
use std::path::Path;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_pp::IncOutcome;
use kiln_source::{FileId, Loc, Span};

use super::{Scratch, lookup, ns, parse_at_compat, row, spell};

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

fn clang_compile_and_run(
    scratch: &Scratch,
    label: &str,
    source: &str,
    compat: u8,
    include_dir: Option<&Path>,
) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let mut cmd = Command::new(&compiler);
    cmd.args(["-std=c++20"]);
    if let Some(dir) = include_dir {
        cmd.arg("-I").arg(dir);
    }
    let output = match cmd.arg(&path).arg("-o").arg(&exe).output() {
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

fn first_udir(ast: &kiln_ast::Ast, path: &[&str]) -> kiln_ast::DeclId {
    ast.members(ns(ast, path))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
        .unwrap_or_else(|| panic!("missing using-directive in {path:?}"))
}

fn find_file_by_suffix(fe: &FrontEnd<'_, '_>, suffix: &str) -> FileId {
    fe.pp
        .record()
        .unwrap()
        .incs()
        .iter()
        .find_map(|r| r.file.filter(|&f| fe.sm.file_name(f).ends_with(suffix)))
        .unwrap_or_else(|| panic!("missing file ending with {suffix}"))
}

fn check_harmless_addition_case(
    scratch: &Scratch,
    (label, donor_decl, donor_name, paste_text, call_must_refuse): (&str, &str, &str, &str, bool),
) {
    let forms = [
        MemberDeclaratorForm::Unrooted,
        MemberDeclaratorForm::ParenthesizedRooted,
        MemberDeclaratorForm::TrailingReturn,
    ];
    let source = format!(
        "int g = 0;\n\
         namespace D {{ {donor_decl} }}\n\
         namespace N {{ void f(int); /*P*/ }}\n\
         void N::f(int x) {{ g = x + 10; }}\n\
         void call_site() {{ N::f(32); }}\n\
         int main() {{ call_site(); return g != 42; }}\n"
    );
    let file = scratch.write(&format!("{label}.cpp"), &source);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, &source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_ns = NsRef::Real(ns(ast, &["N"]));
            let d_ns = ns(ast, &["D"]);
            let added = lookup(ast, d_ns, donor_name);
            let paste_off = source.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let def_id = row(fe, source.find("N::f(int x)").unwrap() + 3, RefRole::Redecl);
            let call_id = row(fe, source.find("N::f(32)").unwrap() + 3, RefRole::Expr);
            let mut outputs = Vec::new();
            for is_move in [false, true] {
                let remove_arr = [(NsRef::Real(d_ns), added)];
                let cf = NsCounterfactual {
                    remove: if is_move { &remove_arr } else { &[] },
                    add: &[(n_ns, added)],
                    ..NsCounterfactual::NONE
                };
                let places = [(added, paste_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|r| panic!("{label} move={is_move}: with_placements {r:?}"));
                let plain = respell_admissible(&session, def_id, 1, n_ns, false)
                    .unwrap_or_else(|r| panic!("{label} move={is_move}: plain {r:?}"));
                assert_eq!(spell(ast, &plain, false), "N::");
                if call_must_refuse {
                    assert_eq!(
                        respell_admissible(&session, call_id, 1, n_ns, false),
                        Err(RequalReason::QualifierUnstable),
                        "{label} move={is_move}: call site must refuse"
                    );
                }
                for form in forms {
                    let edit =
                        respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form)
                            .unwrap_or_else(|r| panic!("{label} move={is_move} {form:?}: {r:?}"));
                    let mut edits =
                        apply_declarator_form(fe, &source, &edit, form, "N::f", "N::".len());
                    if is_move {
                        let cut_start = source.find(donor_decl).unwrap();
                        edits.push((cut_start..cut_start + donor_decl.len(), String::new()));
                    }
                    edits.push((paste_off..paste_off, format!("{paste_text} ")));
                    let mut edited = apply_edits(&source, edits);
                    if call_must_refuse {
                        edited = edited.replace(
                            "void call_site() { N::f(32); }",
                            "void call_site() { void (*fp)(int) = &N::f; fp(32); }",
                        );
                    }
                    outputs.push((
                        format!("{label}-{}-{form:?}", if is_move { "move" } else { "add" }),
                        edited,
                    ));
                }
            }
            outputs
        });
        for (tag, edited) in &compiled {
            clang_compile_and_run(scratch, tag, edited, compat, None);
        }
    }
}

/// WP-4726 (a): harmless additions before a namespace function declarator
/// certify (both add-only and move, across all declarator forms) and the
/// applied edits compile and keep their meaning under clang 19 and 22.
#[test]
fn wp4726_added_overloads_templates_and_friends_certify_and_run() {
    let scratch = Scratch::new();
    let cases: &[(&str, &str, &str, &str, bool)] = &[
        ("overload-long", "void f(long);", "f", "void f(long);", false),
        ("overload-conv-double", "void f(double);", "f", "void f(double);", true),
        ("overload-default-arg", "void f(int, int = 0);", "f", "void f(int, int = 0);", true),
        ("overload-variadic", "void f(int, ...);", "f", "void f(int, ...);", true),
        (
            "template-deduces-int",
            "template<class T> void f(T);",
            "f",
            "template<class T> void f(T);",
            true,
        ),
        (
            "template-default-arg",
            "template<class T = int> void f(T = 0);",
            "f",
            "template<class T = int> void f(T = 0);",
            true,
        ),
        (
            "friend-overload",
            "struct S { friend void f(long); };",
            "S",
            "struct S { friend void f(long); };",
            false,
        ),
        (
            "friend-redecl",
            "struct S { friend void f(int); };",
            "S",
            "struct S { friend void f(int); };",
            false,
        ),
    ];
    for &case in cases {
        check_harmless_addition_case(&scratch, case);
    }
}

/// WP-4726 (a): harmless friend redeclaration placed before `void f(int);`
/// and non-template overload placed before a function template declarator both
/// certify and keep their meaning under clang 19 and 22.
#[test]
fn wp4726_friend_before_decl_and_overload_before_template_certify_and_run() {
    let scratch = Scratch::new();
    let friend_before_src = concat!(
        "int g = 0;\n",
        "namespace D { struct S { friend void f(int); }; }\n",
        "namespace N { /*P*/ void f(int); }\n",
        "void N::f(int x) { g = x + 10; }\n",
        "int main() { N::f(32); return g != 42; }\n",
    );
    let fb_file = scratch.write("friend-before.cpp", friend_before_src);
    for compat in [19, 22] {
        let edited = parse_at_compat(&fb_file, friend_before_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_ns = NsRef::Real(ns(ast, &["N"]));
            let s_decl = lookup(ast, ns(ast, &["D"]), "S");
            let paste_off = friend_before_src.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let def_id =
                row(fe, friend_before_src.find("N::f(int x)").unwrap() + 3, RefRole::Redecl);
            let cf = NsCounterfactual { add: &[(n_ns, s_decl)], ..NsCounterfactual::NONE };
            let places = [(s_decl, paste_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let edit = respell_namespace_declarator_admissible(
                &session,
                def_id,
                1,
                n_ns,
                MemberDeclaratorForm::ParenthesizedRooted,
            )
            .unwrap();
            let mut edits = apply_declarator_form(
                fe,
                friend_before_src,
                &edit,
                MemberDeclaratorForm::ParenthesizedRooted,
                "N::f",
                "N::".len(),
            );
            edits.push((paste_off..paste_off, "struct S { friend void f(int); }; ".to_owned()));
            apply_edits(friend_before_src, edits)
        });
        clang_compile_and_run(&scratch, "friend-before", &edited, compat, None);
    }

    let tmpl_src = concat!(
        "int g = 0;\n",
        "namespace D { void ft(int); }\n",
        "namespace N { template<class T> void ft(T); /*P*/ }\n",
        "template<class T> void N::ft(T x) { g = static_cast<int>(x) + 41; }\n",
        "void call_unadorned() { N::ft(1); }\n",
        "int main() { N::ft<int>(1); return g != 42; }\n",
    );
    let tmpl_file = scratch.write("tmpl-declarator.cpp", tmpl_src);
    for compat in [19, 22] {
        let edited = parse_at_compat(&tmpl_file, tmpl_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_ns = NsRef::Real(ns(ast, &["N"]));
            let added = lookup(ast, ns(ast, &["D"]), "ft");
            let paste_off = tmpl_src.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let def_id = row(fe, tmpl_src.find("N::ft(T x)").unwrap() + 3, RefRole::Redecl);
            let call_id = row(fe, tmpl_src.find("N::ft(1)").unwrap() + 3, RefRole::Expr);
            let cf = NsCounterfactual { add: &[(n_ns, added)], ..NsCounterfactual::NONE };
            let places = [(added, paste_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert!(
                respell_admissible(&session, call_id, 1, n_ns, false).is_err(),
                "unadorned call to template N::ft(1) must refuse when void ft(int) is added"
            );
            let edit = respell_namespace_declarator_admissible(
                &session,
                def_id,
                1,
                n_ns,
                MemberDeclaratorForm::TrailingReturn,
            )
            .unwrap();
            let mut edits = apply_declarator_form(
                fe,
                tmpl_src,
                &edit,
                MemberDeclaratorForm::TrailingReturn,
                "N::ft",
                "N::".len(),
            );
            edits.push((paste_off..paste_off, "void ft(int); ".to_owned()));
            apply_edits(tmpl_src, edits)
                .replace("void call_unadorned() { N::ft(1); }", "void call_unadorned() {}")
        });
        clang_compile_and_run(&scratch, "tmpl-declarator", &edited, compat, None);
    }
}

fn assert_soundness_probes_refuse(scratch: &Scratch, cases: &[(&str, &str, &str, &str, &str)]) {
    for &(label, donor, donor_ns, donor_name, body) in cases {
        let source = format!("{donor}\n{body}");
        let file = scratch.write(&format!("refuse-{label}.cpp"), &source);
        for compat in [19, 22] {
            parse_at_compat(&file, &source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_ns = NsRef::Real(ns(ast, &["N"]));
                let added = lookup(ast, ns(ast, &[donor_ns]), donor_name);
                let paste_off = source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_anchor = if label == "friend-deleted-fn" { "N::g()" } else { "N::f(" };
                let def_off = source.find(def_anchor).unwrap() + 3;
                let def_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(def_off).unwrap());
                let def_id = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (matches!(r.role, RefRole::Redecl | RefRole::SpecTarget)
                            && fe.sm.expansion_loc(r.range.lo) == def_loc)
                            .then_some(id)
                    })
                    .unwrap_or_else(|| panic!("{label}: missing declarator row at {def_off}"));
                let cf = NsCounterfactual { add: &[(n_ns, added)], ..NsCounterfactual::NONE };
                let places = [(added, paste_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|r| panic!("{label}: with_placements {r:?}"));
                assert!(
                    respell_admissible(&session, def_id, 1, n_ns, false).is_err(),
                    "{label} (compat {compat}): plain respell must refuse"
                );
                for form in [
                    MemberDeclaratorForm::Unrooted,
                    MemberDeclaratorForm::ParenthesizedRooted,
                    MemberDeclaratorForm::TrailingReturn,
                ] {
                    assert!(
                        respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form)
                            .is_err(),
                        "{label} (compat {compat}) {form:?}: declarator must refuse"
                    );
                }
            });
        }
    }
}

/// WP-4726 (a) soundness probes for overloads and templates: same
/// parameter-type-list (default arg, top-level const, array decay, noexcept,
/// return mismatch), signature-shifting types, `extern "C"`, and templates
/// added before a function template or explicit specialization MUST refuse.
#[test]
fn wp4726_overload_and_template_soundness_probes_refuse() {
    let scratch = Scratch::new();
    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "same-sig-defarg",
            "namespace D { void f(int = 0); }",
            "D",
            "f",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "same-sig-top-const",
            "namespace D { void f(const int); }",
            "D",
            "f",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "same-sig-array-decay",
            "namespace D { void f(int[]); }",
            "D",
            "f",
            "namespace N { void f(int*); /*P*/ }\nvoid N::f(int* p) { (void)p; }\n",
        ),
        (
            "same-sig-return-conflict",
            "namespace D { int f(int); }",
            "D",
            "f",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "same-sig-noexcept",
            "namespace D { void f(int) noexcept; }",
            "D",
            "f",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "sig-type-shifts",
            "namespace D { using T = long; void f(T); }",
            "D",
            "f",
            "namespace N { using T = int; void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "extern-c-added",
            "namespace D { extern \"C\" void f(double); }",
            "D",
            "f",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "template-before-template",
            "namespace D { template<class T> void f(T); }",
            "D",
            "f",
            "namespace N { template<class T> void f(T); /*P*/ }\ntemplate<class T> void N::f(T x) { (void)x; }\n",
        ),
        (
            "template-before-expl-spec",
            "namespace D { template<class T> void f(T); }",
            "D",
            "f",
            "namespace N { template<class T> void f(T); /*P*/ }\ntemplate<> void N::f(int x) { (void)x; }\n",
        ),
    ];
    assert_soundness_probes_refuse(&scratch, cases);
}

/// WP-4726 (a) soundness probes for friends: friend redeclarations that change
/// linkage, specifiers, attributes, or ODR definitions MUST refuse.
#[test]
fn wp4726_friend_soundness_probes_refuse() {
    let scratch = Scratch::new();
    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "friend-static-linkage",
            "namespace D { struct S { friend void f(int); }; }",
            "D",
            "S",
            "namespace N { /*P*/ static void f(int); }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-extern-c-linkage",
            "namespace D { struct S { friend void f(int); }; }",
            "D",
            "S",
            "namespace N { extern \"C\" void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-return-mismatch",
            "namespace D { struct S { friend int f(int); }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-noexcept-mismatch",
            "namespace D { struct S { friend void f(int) noexcept; }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-definition-odr",
            "namespace D { struct S { friend void f(int) {} }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-default-arg",
            "namespace D { struct S { friend void f(int = 0) {} }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-inline-added",
            "namespace D { struct S { friend inline void f(int); }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-constexpr-mismatch",
            "namespace D { struct S { friend constexpr void f(int); }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nnamespace N { /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-templated-class",
            "namespace D { template<class T> struct S { friend void f(int); }; }",
            "D",
            "S",
            "namespace N { void f(int); /*P*/ }\nvoid N::f(int x) { (void)x; }\n",
        ),
        (
            "friend-deleted-fn",
            "namespace D { struct S { friend void f(int); }; }",
            "D",
            "S",
            "namespace N { /*P*/ void f(int) = delete; void g(); }\nvoid N::g() {}\n",
        ),
        (
            "friend-noreturn-attr",
            "namespace D { struct S { friend void f(int); }; }",
            "D",
            "S",
            "namespace N { [[noreturn]] void f(int); /*P*/ }\n[[noreturn]] void N::f(int) { for (;;) {} }\n",
        ),
    ];
    assert_soundness_probes_refuse(&scratch, cases);
}

/// WP-4726 (b): `RequalSession::with_placements` accepts pastes inside a
/// uniquely-entered included header (via `sm.loc(header, off)` or the live
/// inclusion `Loc`), preserves TU ordering across `#include`, and compiles and
/// runs under clang 19 and 22.
#[test]
fn wp4726_with_placements_included_header_and_tu_order() {
    let scratch = Scratch::new();
    let header_src = concat!(
        "#ifndef WP4726_H\n",
        "#define WP4726_H\n",
        "namespace N {\n",
        "void f(int);\n",
        "}\n",
        "#endif\n",
    );
    let main_src = concat!(
        "int g = 0;\n",
        "namespace other { namespace N { void f(int); } }\n",
        "namespace harmless { int z; }\n",
        "namespace plan_bad { using namespace ::other; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace D { void f(long); }\n",
        "namespace N { void early(); }\n",
        "void N::early() { g += 1; }\n",
        "#include \"wp4726_h.hpp\"\n",
        "#include \"wp4726_h.hpp\"\n",
        "void N::f(int x) { g += x; }\n",
        "int main() { N::early(); N::f(41); return g != 42; }\n",
    );
    scratch.write("wp4726_h.hpp", header_src);
    let main_file = scratch.write("header_main.cpp", main_src);

    for compat in [19, 22] {
        let (edited_header, edited_main) =
            parse_at_compat(&main_file, main_src, compat, |fe, _, _| {
                let ast = fe.ast;
                let h_fid = find_file_by_suffix(fe, "wp4726_h.hpp");
                let tu = NsRef::Real(ast.tu);
                let n_ns = NsRef::Real(ns(ast, &["N"]));
                let added_fn = lookup(ast, ns(ast, &["D"]), "f");
                let bad_udir = first_udir(ast, &["plan_bad"]);
                let ok_udir = first_udir(ast, &["plan_ok"]);
                let pp = fe.pp.record().unwrap();
                let off_in_n = u32::try_from(header_src.find("void f(int);").unwrap()).unwrap();
                let off_tu_hdr = u32::try_from(header_src.find("namespace N {").unwrap()).unwrap();
                let early_id = row(fe, main_src.find("N::early()").unwrap() + 3, RefRole::Redecl);
                let f_id = row(fe, main_src.find("N::f(int x)").unwrap() + 3, RefRole::Redecl);
                let form = MemberDeclaratorForm::ParenthesizedRooted;

                let cf_fn = NsCounterfactual { add: &[(n_ns, added_fn)], ..NsCounterfactual::NONE };
                let pl_fn = [(added_fn, fe.sm.loc(h_fid, off_in_n))];
                let s_fn = RequalSession::with_placements(ast, fe.sm, pp, &cf_fn, &pl_fn).unwrap();
                let edit_f =
                    respell_namespace_declarator_admissible(&s_fn, f_id, 1, n_ns, form).unwrap();
                let pos = usize::try_from(off_in_n).unwrap();
                let edited_header =
                    apply_edits(header_src, vec![(pos..pos, "void f(long); ".into())]);
                let edited_main = apply_edits(
                    main_src,
                    apply_declarator_form(fe, main_src, &edit_f, form, "N::f", "N::".len()),
                );

                let cf_bad = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
                let pl_bad = [(bad_udir, fe.sm.loc(h_fid, off_tu_hdr))];
                let s_bad =
                    RequalSession::with_placements(ast, fe.sm, pp, &cf_bad, &pl_bad).unwrap();
                assert!(respell_admissible(&s_bad, early_id, 1, n_ns, false).is_ok());
                assert_eq!(
                    respell_admissible(&s_bad, f_id, 1, n_ns, false),
                    Err(RequalReason::QualifierUnstable),
                );

                let cf_ok = NsCounterfactual { add: &[(tu, ok_udir)], ..NsCounterfactual::NONE };
                let pl_ok = [(ok_udir, fe.sm.loc(h_fid, off_tu_hdr))];
                let s_ok = RequalSession::with_placements(ast, fe.sm, pp, &cf_ok, &pl_ok).unwrap();
                assert!(respell_admissible(&s_ok, f_id, 1, n_ns, false).is_ok());
                (edited_header, edited_main)
            });
        let run_scratch = Scratch::new();
        run_scratch.write("wp4726_h.hpp", &edited_header);
        clang_compile_and_run(&run_scratch, "hdr-fn", &edited_main, compat, Some(&run_scratch.0));
    }
}

/// WP-4726 (b): header paste respects macro history across `#include`, rejects
/// dead/skipped inclusion instances, unguarded double-includes, and cross-file
/// namespace openings.
#[test]
fn wp4726_with_placements_header_macros_and_refusals() {
    let scratch = Scratch::new();

    // Macro active before paste in header refuses; after `#undef` certifies.
    let macro_hdr = concat!(
        "#pragma once\n",
        "#define other bad_macro\n",
        "namespace N { void f(int); }\n",
        "#undef other\n",
        "namespace N { void after_undef(); }\n",
    );
    let macro_main = concat!(
        "namespace other { int x; }\n",
        "namespace plan { using namespace ::other; }\n",
        "#include \"wp4726_macro.hpp\"\n",
        "void N::f(int) {}\n",
    );
    scratch.write("wp4726_macro.hpp", macro_hdr);
    let macro_file = scratch.write("macro_hdr_main.cpp", macro_main);
    parse_at_compat(&macro_file, macro_main, 22, |fe, _, _| {
        let ast = fe.ast;
        let h_fid = find_file_by_suffix(fe, "wp4726_macro.hpp");
        let udir = ast
            .members(ns(ast, &["plan"]))
            .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
            .unwrap();
        let f_id = row(fe, macro_main.find("N::f(int)").unwrap() + 3, RefRole::Redecl);
        let cf = NsCounterfactual { add: &[(NsRef::Real(ast.tu), udir)], ..NsCounterfactual::NONE };

        let active_off =
            u32::try_from(macro_hdr.find("namespace N { void f(int); }").unwrap()).unwrap();
        let active_pl = [(udir, fe.sm.loc(h_fid, active_off))];
        let active_res =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &active_pl)
                .and_then(|s| respell_admissible(&s, f_id, 1, NsRef::Real(ns(ast, &["N"])), false));
        assert!(active_res.is_err(), "header macro active at paste site must refuse");

        let undef_off =
            u32::try_from(macro_hdr.find("namespace N { void after_undef(); }").unwrap()).unwrap();
        let undef_pl = [(udir, fe.sm.loc(h_fid, undef_off))];
        let undef_sess =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &undef_pl)
                .expect("paste after #undef in header must succeed");
        assert!(
            respell_admissible(&undef_sess, f_id, 1, NsRef::Real(ns(ast, &["N"])), false).is_ok()
        );
    });

    // Dead entered inclusion instance refuses; live instance and raw `sm.loc` succeed.
    wp4726_check_dead_and_invalid_headers(&scratch);
}

fn wp4726_check_dead_and_invalid_headers(scratch: &Scratch) {
    let dead_hdr = concat!(
        "#ifndef WP4726_DEAD_GUARD\n",
        "#define WP4726_DEAD_GUARD\n",
        "namespace N { void h(); }\n",
        "#endif\n",
    );
    let dead_main = concat!(
        "namespace harmless { int z; }\n",
        "namespace plan { using namespace ::harmless; }\n",
        "#define WP4726_DEAD_GUARD\n",
        "#include \"dead_inst.hpp\"\n",
        "#undef WP4726_DEAD_GUARD\n",
        "#include \"dead_inst.hpp\"\n",
        "void N::h() {}\n",
    );
    scratch.write("dead_inst.hpp", dead_hdr);
    let dead_file = scratch.write("dead_inst_main.cpp", dead_main);
    parse_at_compat(&dead_file, dead_main, 22, |fe, _, _| {
        let ast = fe.ast;
        let h_fid = find_file_by_suffix(fe, "dead_inst.hpp");
        let udir = ast
            .members(ns(ast, &["plan"]))
            .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
            .unwrap();
        let off = u32::try_from(dead_hdr.find("namespace N { void h(); }").unwrap()).unwrap();
        let entered: Vec<Loc> = fe
            .pp
            .record()
            .unwrap()
            .incs()
            .iter()
            .filter(|inc| inc.file == Some(h_fid))
            .filter_map(|inc| match inc.outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            })
            .collect();
        assert_eq!(entered.len(), 2);
        let cf = NsCounterfactual { add: &[(NsRef::Real(ast.tu), udir)], ..NsCounterfactual::NONE };
        let dead_pl = [(udir, entered[0].with_offset(off))];
        assert_eq!(
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &dead_pl)
                .err(),
            Some(RequalReason::NoEvidence),
        );
        let live_pl = [(udir, entered[1].with_offset(off))];
        assert!(
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &live_pl)
                .is_ok()
        );
        let raw_pl = [(udir, fe.sm.loc(h_fid, off))];
        assert!(
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &raw_pl)
                .is_ok()
        );
    });

    // Unguarded double-include and cross-file namespace opening still refuse.
    for (tag, hdr_name, hdr, main, anchor) in [
        (
            "unguarded",
            "unguarded.hpp",
            "namespace N { void h(); }\n",
            "namespace D { void g(); }\n#include \"unguarded.hpp\"\n#include \"unguarded.hpp\"\n",
            "void h();",
        ),
        (
            "split",
            "split_opening.hpp",
            "void h();\n",
            "namespace D { void g(); }\nnamespace N {\n#include \"split_opening.hpp\"\n}\n",
            "void h();",
        ),
    ] {
        scratch.write(hdr_name, hdr);
        let f = scratch.write(&format!("{tag}_main.cpp"), main);
        parse_at_compat(&f, main, 22, |fe, _, _| {
            let ast = fe.ast;
            let h_fid = find_file_by_suffix(fe, hdr_name);
            let g = lookup(ast, ns(ast, &["D"]), "g");
            let off = u32::try_from(hdr.find(anchor).unwrap()).unwrap();
            let cf = NsCounterfactual {
                add: &[(NsRef::Real(ns(ast, &["N"])), g)],
                ..NsCounterfactual::NONE
            };
            let pl = [(g, fe.sm.loc(h_fid, off))];
            assert_eq!(
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &pl).err(),
                Some(RequalReason::NoEvidence),
                "{tag} header paste must refuse"
            );
        });
    }
}

/// WP-4726 (b): `RequalSession::with_placements` accepts pastes at the first
/// byte of a namespace member (TU-level namespace opening, out-of-line
/// definition, and member inside a namespace opening), while refusing a
/// destination-opening mismatch.
#[test]
fn wp4726_with_placements_first_byte_of_namespace_member() {
    let scratch = Scratch::new();
    let src = concat!(
        "int g = 0;\n",
        "namespace other { namespace N { void f(int); } }\n",
        "namespace harmless { int z; }\n",
        "namespace plan_bad { using namespace ::other; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace N { void f(int); }\n",
        "void N::f(int x) { g = x; }\n",
        "int main() { N::f(42); return g != 42; }\n",
    );
    let file = scratch.write("member_boundary.cpp", src);
    for compat in [19, 22] {
        let outputs = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let main_fid = fe.main_file.unwrap();
            let tu = NsRef::Real(ast.tu);
            let n_ns = NsRef::Real(ns(ast, &["N"]));
            let bad_udir = ast
                .members(ns(ast, &["plan_bad"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let ok_udir = ast
                .members(ns(ast, &["plan_ok"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let f_id = row(fe, src.find("N::f(int x)").unwrap() + 3, RefRole::Redecl);

            // Wrong opening: occurrence 0 of `namespace N { void f(int); }` is inside `other`.
            let inside_other_off =
                u32::try_from(src.find("namespace N { void f(int); }").unwrap()).unwrap();
            let cf_bad = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
            let pl_wrong = [(bad_udir, fe.sm.loc(main_fid, inside_other_off))];
            assert_eq!(
                RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf_bad,
                    &pl_wrong
                )
                .err(),
                Some(RequalReason::NoEvidence),
            );

            let tu_n_off = src.rfind("namespace N { void f(int); }").unwrap();
            let pl_bad = [(bad_udir, fe.sm.loc(main_fid, u32::try_from(tu_n_off).unwrap()))];
            let s_bad = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_bad,
                &pl_bad,
            )
            .expect("first byte of TU-level namespace N must succeed");
            assert_eq!(
                respell_admissible(&s_bad, f_id, 1, n_ns, false),
                Err(RequalReason::QualifierUnstable),
            );

            let cf_ok_tu = NsCounterfactual { add: &[(tu, ok_udir)], ..NsCounterfactual::NONE };
            let cf_ok_n = NsCounterfactual { add: &[(n_ns, ok_udir)], ..NsCounterfactual::NONE };
            let def_off = src.find("void N::f(int x)").unwrap();
            let inner_f_off = src.rfind("void f(int);").unwrap();
            let mut edited_list = Vec::new();
            for (tag, cf, off) in [
                ("first-byte-tu-ns", &cf_ok_tu, tu_n_off),
                ("first-byte-tu-def", &cf_ok_tu, def_off),
                ("first-byte-inner-fn", &cf_ok_n, inner_f_off),
            ] {
                let pl = [(ok_udir, fe.sm.loc(main_fid, u32::try_from(off).unwrap()))];
                let s =
                    RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), cf, &pl)
                        .unwrap_or_else(|r| panic!("{tag}: with_placements {r:?}"));
                let edit = respell_namespace_declarator_admissible(
                    &s,
                    f_id,
                    1,
                    n_ns,
                    MemberDeclaratorForm::Unrooted,
                )
                .unwrap_or_else(|r| panic!("{tag}: respell {r:?}"));
                let mut edits = apply_declarator_form(
                    fe,
                    src,
                    &edit,
                    MemberDeclaratorForm::Unrooted,
                    "N::f",
                    "N::".len(),
                );
                edits.push((off..off, "using namespace ::harmless; ".to_owned()));
                edited_list.push((tag, apply_edits(src, edits)));
            }
            edited_list
        });
        for (tag, edited) in &outputs {
            clang_compile_and_run(&scratch, tag, edited, compat, None);
        }
    }
}

/// WP-4726 (c): an added declaration that conflicts with a later kept
/// definition is refused at earlier sites as well (same name, unrelated name,
/// added using-declaration, and carried friend), while a non-conflicting late
/// addition still certifies at earlier sites.
#[test]
fn wp4726_late_conflicting_addition_refused_at_earlier_sites() {
    let scratch = Scratch::new();
    let source = concat!(
        "int g = 0;\n",
        "namespace other { int late_var; }\n",
        "namespace bad_same_var { int f; }\n",
        "namespace bad_same_ret { int f(int); }\n",
        "namespace bad_unrel { int late_var = 1; }\n",
        "namespace bad_using { using ::other::late_var; }\n",
        "namespace bad_friend { struct Bad { friend int f(int); }; }\n",
        "namespace ok_late { void f(double); }\n",
        "namespace N { void f(int); }\n",
        "void early_call() { N::f(42); }\n",
        "void N::f(int x) { g = x; }\n",
        "namespace N { /*LATE*/ }\n",
        "namespace N { int late_var = 2; }\n",
        "int main() { early_call(); return g != 42; }\n",
    );
    let file = scratch.write("late_conflict.cpp", source);

    for compat in [19, 22] {
        let control_edited = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let n_ns = NsRef::Real(ns(ast, &["N"]));
            let late_off = source.find("/*LATE*/").unwrap();
            let late_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(late_off).unwrap());
            let call_id = row(fe, source.find("N::f(42)").unwrap() + 3, RefRole::Expr);
            let def_id = row(fe, source.find("N::f(int x)").unwrap() + 3, RefRole::Redecl);
            let form = MemberDeclaratorForm::Unrooted;
            for (label, donor_ns, donor_name) in [
                ("same-name-var", "bad_same_var", "f"),
                ("same-name-ret", "bad_same_ret", "f"),
                ("unrelated-var", "bad_unrel", "late_var"),
                ("added-using", "bad_using", "late_var"),
                ("carried-friend", "bad_friend", "Bad"),
            ] {
                let d_ns = ns(ast, &[donor_ns]);
                let added = if donor_ns == "bad_using" {
                    ast.members(d_ns).find(|&d| ast.decls.get(d).kind() == DeclKind::Using).unwrap()
                } else {
                    lookup(ast, d_ns, donor_name)
                };
                let cf = NsCounterfactual { add: &[(n_ns, added)], ..NsCounterfactual::NONE };
                let places = [(added, late_loc)];
                let session = RequalSession::with_placements(ast, fe.sm, pp, &cf, &places).unwrap();
                assert_eq!(
                    respell_admissible(&session, call_id, 1, n_ns, false),
                    Err(RequalReason::NoEvidence),
                    "{label} call"
                );
                assert_eq!(
                    respell_admissible(&session, def_id, 1, n_ns, false),
                    Err(RequalReason::NoEvidence),
                    "{label} def"
                );
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form),
                    Err(RequalReason::NoEvidence),
                    "{label} shaped"
                );
            }
            let ok_fn = lookup(ast, ns(ast, &["ok_late"]), "f");
            let ok_cf = NsCounterfactual { add: &[(n_ns, ok_fn)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_fn, late_loc)];
            let ok_session =
                RequalSession::with_placements(ast, fe.sm, pp, &ok_cf, &ok_places).unwrap();
            assert!(respell_admissible(&ok_session, call_id, 1, n_ns, false).is_ok());
            let edit = respell_namespace_declarator_admissible(&ok_session, def_id, 1, n_ns, form)
                .unwrap();
            let mut edits = apply_declarator_form(fe, source, &edit, form, "N::f", "N::".len());
            edits.push((late_off..late_off, "void f(double); ".to_owned()));
            apply_edits(source, edits)
        });
        clang_compile_and_run(&scratch, "late-ok-control", &control_edited, compat, None);
    }
}
