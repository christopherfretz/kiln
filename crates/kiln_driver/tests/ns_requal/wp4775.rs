//! WP-4775: `[dcl.fct.default]/4` default-argument accumulation, redefinition,
//! and ordering checks across counterfactual redeclarations of functions and
//! function templates (placed and unplaced).

use std::ops::Range;
use std::process::Command;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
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
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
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
    let path = scratch.write(&format!("reject-{label}-{compat}.cpp"), source);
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

/// Returns the `nth` (0-based, declaration order) member named `name` in `ns_decl`.
fn nth_member(
    ast: &kiln_ast::Ast,
    ns_decl: kiln_ast::DeclId,
    name: &str,
    nth: usize,
) -> kiln_ast::DeclId {
    ast.members(ns_decl)
        .filter(|&d| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name}[{nth}]"))
}

fn assert_all_forms_refuse(
    session: &RequalSession<'_, '_>,
    def_id: kiln_ast::written_refs::WrittenRefId,
    n_ns: NsRef,
    ctx: &str,
) {
    assert!(
        respell_admissible(session, def_id, 1, n_ns, false).is_err(),
        "{ctx}: plain must refuse"
    );
    for form in FORMS {
        assert!(
            respell_namespace_declarator_admissible(session, def_id, 1, n_ns, form).is_err(),
            "{ctx} {form:?}: declarator must refuse"
        );
    }
}

struct RefuseEditCase {
    label: &'static str,
    source: &'static str,
    edited: &'static str,
    target_name: &'static str,
    target_nth: usize,
    remove_from_n: bool,
    add_to_ns: Option<&'static str>,
    also_unplaced: bool,
}

fn run_refuse_case(scratch: &Scratch, case: &RefuseEditCase) {
    let file = scratch.write(&format!("wp4775-{}.cpp", case.label), case.source);
    for compat in [19, 22] {
        clang_must_reject(scratch, case.label, case.edited, compat);
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_member(ast, n_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove_arr = [(n_ns, target)];
            let add_arr = case.add_to_ns.map(|dst| [(NsRef::Real(ns(ast, &[dst])), target)]);
            let cf = NsCounterfactual {
                remove: if case.remove_from_n { &remove_arr } else { &[] },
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

/// `[dcl.fct.default]/4` (WP-4775): reordering, duplicating, removing, or
/// splitting default-argument redeclarations (within `N`, out of `N`, or
/// remove-only, for both functions and function templates, placed and unplaced)
/// refuses across plain respell and all declarator forms, and both clang 19
/// and 22 reject every edited program.
#[test]
fn wp4775_default_arg_reordering_and_removal_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    let cases = [
        RefuseEditCase {
            label: "reorder-2nd-before-1st-move",
            source: "namespace N {\n/*P*/\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\nvoid f(int = 1, int);\nvoid f(int, int = 0);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 1,
            remove_from_n: true,
            add_to_ns: Some("N"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "reorder-2nd-before-1st-add-only",
            source: "namespace N {\n/*P*/\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\nvoid f(int = 1, int);\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 1,
            remove_from_n: false,
            add_to_ns: Some("N"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "move-1st-after-2nd",
            source: "namespace N {\nvoid f(int, int = 0);\nvoid f(int = 1, int);\n/*P*/\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\nvoid f(int = 1, int);\nvoid f(int, int = 0);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 0,
            remove_from_n: true,
            add_to_ns: Some("N"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "remove-only-1st-orphans-2nd",
            source: "namespace N {\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 0,
            remove_from_n: true,
            add_to_ns: None,
            also_unplaced: false,
        },
        RefuseEditCase {
            label: "move-1st-to-other-ns-orphans-2nd",
            source: "namespace M { /*P*/ }\nnamespace N {\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace M { void f(int, int = 0); }\nnamespace N {\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 0,
            remove_from_n: true,
            add_to_ns: Some("M"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "move-2nd-to-other-ns-missing-default",
            source: "namespace M { /*P*/ }\nnamespace N {\nvoid f(int, int = 0);\nvoid f(int = 1, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace M { void f(int = 1, int); }\nnamespace N {\nvoid f(int, int = 0);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 1,
            remove_from_n: true,
            add_to_ns: Some("M"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "add-only-duplicate-default-arg",
            source: "namespace N {\n/*P*/\nvoid f(int = 1);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\nvoid f(int = 1);\nvoid f(int = 1);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "f",
            target_nth: 0,
            remove_from_n: false,
            add_to_ns: Some("N"),
            also_unplaced: true,
        },
        RefuseEditCase {
            label: "fn-template-reorder-no-default-before-default",
            source: "namespace N {\n/*P*/\ntemplate<class T> void ft(T, int = 0);\ntemplate<class T> void ft(T, int);\nvoid g();\n}\nvoid N::g() {}\n",
            edited: "namespace N {\ntemplate<class T> void ft(T, int);\ntemplate<class T> void ft(T, int = 0);\nvoid g();\n}\nvoid N::g() {}\n",
            target_name: "ft",
            target_nth: 1,
            remove_from_n: true,
            add_to_ns: Some("N"),
            also_unplaced: true,
        },
    ];
    for case in &cases {
        run_refuse_case(&scratch, case);
    }
}

fn run_valid_reorder_case(
    scratch: &Scratch,
    (label, moved_text, target_name, target_nth, source): (&str, &str, &str, usize, &str),
) {
    let file = scratch.write(&format!("wp4775-ok-{label}.cpp"), source);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_member(ast, n_decl, target_name, target_nth);
            let paste_off = source.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let def_id = row(fe, source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let cf = NsCounterfactual {
                remove: &[(n_ns, target)],
                add: &[(n_ns, target)],
                ..NsCounterfactual::NONE
            };
            let places = [(target, paste_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap_or_else(|r| panic!("{label}: with_placements {r:?}"));
            let plain = respell_admissible(&session, def_id, 1, n_ns, false)
                .unwrap_or_else(|r| panic!("{label} c{compat}: plain {r:?}"));
            assert_eq!(spell(ast, &plain, false), "N::");
            let mut outputs = Vec::new();
            for form in FORMS {
                let edit = respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form)
                    .unwrap_or_else(|r| panic!("{label} c{compat} {form:?}: {r:?}"));
                let mut edits = apply_declarator_form(fe, source, &edit, form, "N::g", "N::".len());
                let cut_start = source.find(moved_text).unwrap();
                edits.push((cut_start..cut_start + moved_text.len(), String::new()));
                edits.push((paste_off..paste_off, format!("{moved_text} ")));
                outputs.push((format!("{label}-{form:?}"), apply_edits(source, edits)));
            }
            outputs
        });
        for (tag, edited) in &compiled {
            clang_compile_and_run(scratch, tag, edited, compat);
        }
    }
}

/// `[dcl.fct.default]/4` (WP-4775) controls: valid non-breaking reorders of
/// function declarations (moving a defaultless redeclaration before a full-
/// suffix default declaration, moving a full-suffix default declaration before
/// a defaultless one, moving a 2nd accumulated-default declaration while
/// keeping it after the 1st, or moving a single-declaration function template
/// with defaults) still certify across plain respell and all declarator forms,
/// and the applied edits compile and run under clang 19 and 22.
#[test]
fn wp4775_valid_default_arg_reorders_certify_and_run() {
    let scratch = Scratch::new();
    let cases = [
        (
            "move-plain-before-suffix",
            "void f(int, int);",
            "f",
            1usize,
            "int res = 0;\n\
             namespace N {\n  /*P*/\n  void f(int, int = 40);\n  void f(int, int);\n  void g();\n}\n\
             void N::f(int a, int b) { res += a + b; }\n\
             void N::g() { N::f(2); }\n\
             int main() { N::g(); return res != 42; }\n",
        ),
        (
            "move-suffix-before-plain",
            "void f(int, int = 40);",
            "f",
            1usize,
            "int res = 0;\n\
             namespace N {\n  /*P*/\n  void f(int, int);\n  void f(int, int = 40);\n  void g();\n}\n\
             void N::f(int a, int b) { res += a + b; }\n\
             void N::g() { N::f(2); }\n\
             int main() { N::g(); return res != 42; }\n",
        ),
        (
            "move-plain-before-full-defaults",
            "void f(int, int);",
            "f",
            1usize,
            "int res = 0;\n\
             namespace N {\n  /*P*/\n  void f(int = 10, int = 32);\n  void f(int, int);\n  void g();\n}\n\
             void N::f(int a, int b) { res += a + b; }\n\
             void N::g() { N::f(); }\n\
             int main() { N::g(); return res != 42; }\n",
        ),
        (
            "move-2nd-stays-after-1st",
            "void f(int = 2, int);",
            "f",
            1usize,
            "int res = 0;\n\
             namespace N {\n  void f(int, int = 40);\n  /*P*/\n  void f(int = 2, int);\n  void g();\n}\n\
             void N::f(int a, int b) { res += a + b; }\n\
             void N::g() { N::f(); }\n\
             int main() { N::g(); return res != 42; }\n",
        ),
        (
            "move-single-fn-template-with-default",
            "template<class T> void ft(T a, int b = 40) { res += static_cast<int>(a) + b; }",
            "ft",
            0usize,
            "int res = 0;\n\
             namespace N {\n  /*P*/\n  template<class T> void ft(T a, int b = 40) { res += static_cast<int>(a) + b; }\n  void g();\n}\n\
             void N::g() { N::ft(2); }\n\
             int main() { N::g(); return res != 42; }\n",
        ),
    ];
    for case in cases {
        run_valid_reorder_case(&scratch, case);
    }
}
