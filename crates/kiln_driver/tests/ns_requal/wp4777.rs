//! WP-4777: default-argument reachability (`[dcl.fct.default]/4`,
//! `[over.match.viable]`, `[temp.param]/14`) to call and template-id use sites
//! under counterfactual namespace edits (placed and unplaced).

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
    let path = scratch.write(&format!("wp4777-ok-{label}-{compat}.cpp"), source);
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
    let path = scratch.write(&format!("wp4777-rej-{label}-{compat}.cpp"), source);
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
/// (including out-of-line member definitions written inside `ns_decl`) whose
/// identifier or operator/constructor name matches `name`.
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
            match name {
                "operator()" => dn.as_operator() == Some(kiln_ast::names::OverloadedOperator::Call),
                "S::S" => ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::CXXConstructor,
                _ => dn.as_ident().is_some_and(|s| ast.symbols().as_str(s) == name),
            }
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing lexical member {name}[{nth}]"))
}

fn assert_all_forms_refuse(
    session: &RequalSession<'_, '_>,
    def_id: kiln_ast::written_refs::WrittenRefId,
    extra_expr_row: Option<kiln_ast::written_refs::WrittenRefId>,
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
    if let Some(expr_id) = extra_expr_row {
        assert!(
            respell_admissible(session, expr_id, 1, n_ns, false).is_err(),
            "{ctx}: expr call row must refuse"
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
    /// Optional substring locating an `N::...` `RefRole::Expr` row to assert refuses too.
    expr_needle: Option<(&'static str, usize)>,
}

fn run_refuse_case(scratch: &Scratch, case: &RefuseCase) {
    let file = scratch.write(&format!("wp4777-{}.cpp", case.label), case.source);
    for compat in [19, 22] {
        clang_must_reject(scratch, case.label, case.edited, compat);
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_lex_member(ast, n_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let extra_expr = case.expr_needle.map(|(needle, delta)| {
                let off = case.source.find(needle).unwrap() + delta;
                row(fe, off, RefRole::Expr)
            });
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
                    extra_expr,
                    n_ns,
                    &format!("{} placed c{compat}", case.label),
                );
            } else {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    extra_expr,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
            if case.also_unplaced {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    extra_expr,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
        });
    }
}

const FN_REFUSE_CASES: &[RefuseCase] = &[
    // Exact WP-4777 repro: move 2nd `f` after `h()` (placed + unplaced).
    RefuseCase {
        label: "repro_move_after_call",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n\
                     namespace N { void f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // Exact WP-4777 repro: remove-only of 2nd `f`.
    RefuseCase {
        label: "repro_remove_only",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // Moving 2nd `f` into a different namespace `M` placed BEFORE `h()`
    // while 1st `f` stays in `N`: `N::f` loses its default!
    RefuseCase {
        label: "partial_move_f2_to_other_ns_before_call",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     namespace M { /*P*/ }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     namespace M { void f(int, int = 0); }\n\
                     void N::g() {}\n\
                     void h() { N::f(1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("M"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // Moving the caller `h()` between `f1` and `f2` without touching `f`.
    RefuseCase {
        label: "move_caller_between_f1_and_f2",
        source: "namespace N {\n\
                     void f(int, int);\n\
                     /*P*/\n\
                     void f(int, int = 0);\n\
                     void h() { f(1); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     void f(int, int);\n\
                     void h() { f(1); }\n\
                     void f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // ADL call `f(N::Tag{})`: move 2nd `f` after call (placed + unplaced).
    RefuseCase {
        label: "adl_move_after_call",
        source: "namespace N { struct Tag {}; void f(Tag, int); void f(Tag, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     void h() { f(N::Tag{}); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N { struct Tag {}; void f(Tag, int); void g(); }\n\
                     void N::g() {}\n\
                     void h() { f(N::Tag{}); }\n\
                     namespace N { void f(Tag, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // ADL call `f(N::Tag{})`: remove-only.
    RefuseCase {
        label: "adl_remove_only",
        source: "namespace N { struct Tag {}; void f(Tag, int); void f(Tag, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     void h() { f(N::Tag{}); }\n",
        edited: "namespace N { struct Tag {}; void f(Tag, int); void g(); }\n\
                     void N::g() {}\n\
                     void h() { f(N::Tag{}); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: None,
    },
    // `using N::f;` snapshots defaults at the `using`-declaration in clang 19 & 22:
    // moving `f2` between `using N::f;` and `h()` still breaks `f(1)`.
    RefuseCase {
        label: "using_decl_snapshot_move_after_using",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     using N::f;\n\
                     namespace N { /*P*/ }\n\
                     void h() { f(1); }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     using N::f;\n\
                     namespace N { void f(int, int = 0); }\n\
                     void h() { f(1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Out-of-line member function default argument (`obj.m(1)`): moving
    // caller `h` between `struct S` and `void S::m(int, int = 0) {}`.
    RefuseCase {
        label: "out_of_line_member_call",
        source: "namespace N {\n\
                     struct S { void m(int, int); };\n\
                     /*P*/\n\
                     void S::m(int, int = 0) {}\n\
                     void h() { S s; s.m(1); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { void m(int, int); };\n\
                     void h() { S s; s.m(1); }\n\
                     void S::m(int, int = 0) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Out-of-line `operator()` default argument (`s(1)`).
    RefuseCase {
        label: "out_of_line_operator_call",
        source: "namespace N {\n\
                     struct S { void operator()(int, int); };\n\
                     /*P*/\n\
                     void S::operator()(int, int = 0) {}\n\
                     void h() { S s; s(1); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { void operator()(int, int); };\n\
                     void h() { S s; s(1); }\n\
                     void S::operator()(int, int = 0) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Out-of-line constructor default argument (`S s(1)`, `S(1)`, `new S(1)`, mem-init).
    RefuseCase {
        label: "out_of_line_ctor_var",
        source: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     /*P*/\n\
                     S::S(int, int = 0) {}\n\
                     void h() { S s(1); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     void h() { S s(1); }\n\
                     S::S(int, int = 0) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "out_of_line_ctor_new_and_mem_init",
        source: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     /*P*/\n\
                     S::S(int, int = 0) {}\n\
                     S* make() { return new S(1); }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     S* make() { return new S(1); }\n\
                     S::S(int, int = 0) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "make",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "out_of_line_ctor_mem_init",
        source: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     /*P*/\n\
                     S::S(int, int = 0) {}\n\
                     struct D : S { D() : S(1) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     struct S { S(int, int); };\n\
                     struct D : S { D() : S(1) {} };\n\
                     S::S(int, int = 0) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "D",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Friend function with default argument inside a moved class definition.
    RefuseCase {
        label: "friend_default_in_moved_class",
        source: "namespace N {\n\
                     struct A;\n\
                     struct A { friend void f(A*, int = 0) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { f((N::A*)0); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     struct A;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { f((N::A*)0); }\n\
                     namespace N { struct A { friend void f(A*, int = 0) {} }; }\n",
        target_name: "A",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Non-dependent call inside an uninstantiated template.
    RefuseCase {
        label: "uninstantiated_template_nondep_call",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     template<class T> void t(T) { N::f(1); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     template<class T> void t(T) { N::f(1); }\n\
                     namespace N { void f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // Dependent qualified call inside a template instantiated AFTER `/*P*/`.
    RefuseCase {
        label: "instantiated_template_dep_call_after_paste",
        source: "namespace N { void f(int, int); void f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     template<class T> void t(T x) { N::f(x); }\n\
                     namespace N { /*P*/ }\n\
                     void u() { t(1); }\n",
        edited: "namespace N { void f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     template<class T> void t(T x) { N::f(x); }\n\
                     namespace N { void f(int, int = 0); }\n\
                     void u() { t(1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Default argument of another function calling `N::f(1)`.
    RefuseCase {
        label: "fn_default_inside_another_default_arg",
        source: "namespace N { int f(int, int); int f(int, int = 0); void g(); }\n\
                     void N::g() {}\n\
                     void k(int = N::f(1));\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N { int f(int, int); void g(); }\n\
                     void N::g() {}\n\
                     void k(int = N::f(1));\n\
                     namespace N { int f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // Function template default function argument removed (1st decl carries `int = 0`).
    RefuseCase {
        label: "fn_template_default_fn_arg_remove",
        source: "namespace N {\n\
                     template<class T> void ft(T, int = 0);\n\
                     template<class T> void ft(T, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        edited: "namespace N {\n\
                     template<class T> void ft(T, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        target_name: "ft",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1)", 3)),
    },
];

/// Default function-argument reachability refusals (`[dcl.fct.default]/4`,
/// `[over.match.viable]`, WP-4777): moving or removing a redeclaration that
/// supplies a used default argument (qualified, ADL, `using`-decl, out-of-line
/// member/`operator()`/constructor, friend, template body, or moving the caller
/// ahead of the default) refuses for both `N::g` and the call row, and both
/// clang 19 and 22 reject every edited program.
#[test]
fn wp4777_fn_default_arg_reachability_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    for case in FN_REFUSE_CASES {
        run_refuse_case(&scratch, case);
    }
}

const TMPL_REFUSE_CASES: &[RefuseCase] = &[
    RefuseCase {
        label: "class_tmpl_move_after_use",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C<int> x; }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C<int> x; }\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "class_tmpl_remove_only",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C<int> x; }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C<int> x; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: None,
    },
    RefuseCase {
        label: "class_tmpl_explicit_spec_omitting_default",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<> struct N::C<int> {};\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<> struct N::C<int> {};\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "class_tmpl_ctad_needs_default",
        source: "namespace N {\n\
                     template<class T, class U> struct C { C(T) {} };\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C x(1); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C { C(T) {} };\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::C x(1); }\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "class_tmpl_dep_in_uninstantiated_template",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<class T> void t() { N::C<T>* p = nullptr; }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<class T> void t() { N::C<T>* p = nullptr; }\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "var_tmpl_move_after_use",
        source: "namespace N {\n\
                     template<class T, class U> extern int v;\n\
                     template<class T, class U = int> int v = 1;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::v<int>; }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> extern int v;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::v<int>; }\n\
                     namespace N { template<class T, class U = int> int v = 1; }\n",
        target_name: "v",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::v<int>", 3)),
    },
    RefuseCase {
        label: "fn_tmpl_explicit_arg_omitting_default_remove",
        source: "namespace N {\n\
                     template<class T, class U> int ft() { return 0; }\n\
                     template<class T, class U = int> int ft();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft<int>(); }\n",
        edited: "namespace N {\n\
                     template<class T, class U> int ft() { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft<int>(); }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft<int>()", 3)),
    },
    RefuseCase {
        label: "fn_tmpl_explicit_arg_omitting_default",
        source: "namespace N {\n\
                     template<class T, class U> int ft();\n\
                     template<class T, class U = int> int ft() { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft<int>(); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> int ft();\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft<int>(); }\n\
                     namespace N { template<class T, class U = int> int ft() { return 0; } }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::ft<int>()", 3)),
    },
    RefuseCase {
        label: "fn_tmpl_deduced_plus_default_remove",
        source: "namespace N {\n\
                     template<class T, class U> int ft(T) { return 0; }\n\
                     template<class T, class U = int> int ft(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft(1); }\n",
        edited: "namespace N {\n\
                     template<class T, class U> int ft(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft(1); }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1)", 3)),
    },
    RefuseCase {
        label: "fn_tmpl_deduced_plus_default",
        source: "namespace N {\n\
                     template<class T, class U> int ft(T);\n\
                     template<class T, class U = int> int ft(T) { return 0; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft(1); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> int ft(T);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int h() { return N::ft(1); }\n\
                     namespace N { template<class T, class U = int> int ft(T) { return 0; } }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::ft(1)", 3)),
    },
    RefuseCase {
        label: "class_tmpl_c_style_cast_and_base",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { (void)(N::C<int>*)0; }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { (void)(N::C<int>*)0; }\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "class_tmpl_base_specifier",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct D : N::C<int> {};\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct D : N::C<int> {};\n\
                     namespace N { template<class T, class U = int> struct C; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    RefuseCase {
        label: "move_alias_between_c1_and_c2",
        source: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     /*P*/\n\
                     template<class T, class U = int> struct C;\n\
                     using Alias = C<int>;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T, class U> struct C {};\n\
                     using Alias = C<int>;\n\
                     template<class T, class U = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "Alias",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
];

/// Default template-argument reachability refusals (`[temp.param]/14`,
/// WP-4777): moving or removing a template redeclaration supplying a default
/// template argument used by a class template-id, explicit specialization,
/// CTAD, dependent template-id, variable template-id, or function template-id
/// (explicit or deduced+defaulted) refuses, and both clang 19 and 22 reject
/// every edited program.
#[test]
fn wp4777_tmpl_default_arg_reachability_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    for case in TMPL_REFUSE_CASES {
        run_refuse_case(&scratch, case);
    }
}

struct ControlCase {
    label: &'static str,
    source: &'static str,
    edited_prefix: &'static str,
    main_tail: &'static str,
    target_name: &'static str,
    target_nth: usize,
    add_to_ns: Option<&'static str>,
    also_unplaced: bool,
    expr_needle: Option<(&'static str, usize)>,
}

const CONTROL_CASES: &[ControlCase] = &[
    ControlCase {
        label: "call_passes_all_args_move_after",
        source: "namespace N {\n\
                     int f(int a, int b) { return a + b; }\n\
                     int f(int, int = 10);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::f(1, 2); }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::f(1, 2); }\n\
                        namespace N { int f(int, int = 10); }\n\
                        int main() { return (N::g() == 1 && h() == 3) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1, 2)", 3)),
    },
    ControlCase {
        label: "call_passes_all_args_remove_only",
        source: "namespace N {\n\
                     int f(int a, int b) { return a + b; }\n\
                     int f(int, int = 10);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::f(1, 2); }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::f(1, 2); }\n\
                        int main() { return (N::g() == 1 && h() == 3) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::f(1, 2)", 3)),
    },
    ControlCase {
        label: "used_default_from_kept_earlier_decl",
        source: "namespace N {\n\
                     int f(int a, int b, int c = 30) { return a + b + c; }\n\
                     int f(int, int = 20, int);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::f(1, 2); }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b, int c = 30) { return a + b + c; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::f(1, 2); }\n\
                        namespace N { int f(int, int = 20, int); }\n\
                        int main() { return (N::g() == 1 && h() == 33) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: false,
        expr_needle: Some(("N::f(1, 2)", 3)),
    },
    ControlCase {
        label: "move_default_decl_still_before_call",
        source: "namespace N {\n\
                     int f(int a, int b) { return a + b; }\n\
                     int f(int, int = 10);\n\
                     /*P*/\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::f(1); }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b) { return a + b; }\n\
                            int f(int, int = 10);\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::f(1); }\n\
                        int main() { return (N::g() == 1 && h() == 11) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: false,
        expr_needle: None,
    },
    ControlCase {
        label: "move_defaultless_redecl_after_call",
        source: "namespace N {\n\
                     int f(int a, int b = 10) { return a + b; }\n\
                     int f(int, int);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::f(1); }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b = 10) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::f(1); }\n\
                        namespace N { int f(int, int); }\n\
                        int main() { return (N::g() == 1 && h() == 11) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    ControlCase {
        label: "move_caller_still_after_default",
        source: "namespace N {\n\
                     int f(int a, int b) { return a + b; }\n\
                     int f(int, int = 10);\n\
                     /*P*/\n\
                     int h() { return f(1); }\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b) { return a + b; }\n\
                            int f(int, int = 10);\n\
                            int h() { return f(1); }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint main() { return (N::g() == 1 && N::h() == 11) ? 0 : 1; }\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: false,
        expr_needle: None,
    },
    ControlCase {
        label: "out_of_line_member_passes_all_args",
        source: "namespace N {\n\
                     struct S { int x; S(int, int); int m(int, int); int operator()(int, int); };\n\
                     /*P*/\n\
                     S::S(int a, int b = 10) : x(a + b) {}\n\
                     int S::m(int a, int b = 10) { return a + b; }\n\
                     int S::operator()(int a, int b = 10) { return a + b; }\n\
                     int h() { S s(1, 2); return s.x + s.m(1, 2) + s(1, 2); }\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n",
        edited_prefix: "namespace N {\n\
                            struct S { int x; S(int, int); int m(int, int); int operator()(int, int); };\n\
                            int h() { S s(1, 2); return s.x + s.m(1, 2) + s(1, 2); }\n\
                            S::S(int a, int b = 10) : x(a + b) {}\n\
                            int S::m(int a, int b = 10) { return a + b; }\n\
                            int S::operator()(int a, int b = 10) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint main() { return (N::g() == 1 && N::h() == 9) ? 0 : 1; }\n",
        target_name: "h",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    ControlCase {
        label: "class_tmpl_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U> struct C { int v = 7; };\n\
                     template<class T, class U = int> struct C;\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { N::C<int, long> x; return x.v; }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> struct C { int v = 7; };\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { N::C<int, long> x; return x.v; }\n\
                        namespace N { template<class T, class U = int> struct C; }\n\
                        int main() { return (N::g() == 1 && h() == 7) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    ControlCase {
        label: "class_tmpl_ctad_deduces_all_args",
        source: "namespace N {\n\
                     template<class T, class U> struct C { int v; C(T a, U b) : v(int(a + b)) {} };\n\
                     template<class T, class U = int> struct C;\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { N::C x(1, 2L); return x.v; }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> struct C { int v; C(T a, U b) : v(int(a + b)) {} };\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { N::C x(1, 2L); return x.v; }\n\
                        namespace N { template<class T, class U = int> struct C; }\n\
                        int main() { return (N::g() == 1 && h() == 3) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    ControlCase {
        label: "class_tmpl_move_default_still_before_use",
        source: "namespace N {\n\
                     template<class T, class U> struct C { int v = 5; };\n\
                     template<class T, class U = int> struct C;\n\
                     /*P*/\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { N::C<int> x; return x.v; }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> struct C { int v = 5; };\n\
                            template<class T, class U = int> struct C;\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { N::C<int> x; return x.v; }\n\
                        int main() { return (N::g() == 1 && h() == 5) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: false,
        expr_needle: None,
    },
    ControlCase {
        label: "var_tmpl_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U> extern int v;\n\
                     template<class T, class U = int> int v = 9;\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::v<int, long>; }\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> extern int v;\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::v<int, long>; }\n\
                        namespace N { template<class T, class U = int> int v = 9; }\n\
                        int main() { return (N::g() == 1 && h() == 9) ? 0 : 1; }\n",
        target_name: "v",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::v<int, long>", 3)),
    },
    ControlCase {
        label: "fn_tmpl_explicit_all_args",
        source: "namespace N {\n\
                     template<class T, class U> int ft() { return 4; }\n\
                     template<class T, class U = int> int ft();\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::ft<int, long>(); }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> int ft() { return 4; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::ft<int, long>(); }\n\
                        int main() { return (N::g() == 1 && h() == 4) ? 0 : 1; }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft<int, long>()", 3)),
    },
    ControlCase {
        label: "fn_tmpl_deduces_defaulted_param",
        source: "namespace N {\n\
                     template<class T, class U> int ft(T a, U b) { return int(a + b); }\n\
                     template<class T, class U = int> int ft(T, U);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::ft(1, 2L); }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> int ft(T a, U b) { return int(a + b); }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::ft(1, 2L); }\n\
                        int main() { return (N::g() == 1 && h() == 3) ? 0 : 1; }\n",
        target_name: "ft",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1, 2L)", 3)),
    },
    // F1 control: decltype call passing all arguments certifies.
    ControlCase {
        label: "type_decltype_all_args",
        source: "namespace N {\n\
                     int f(int a, int b) { return a + b; }\n\
                     int f(int, int = 10);\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     decltype(N::f(1, 2)) v = 3;\n\
                     namespace N { /*P*/ }\n",
        edited_prefix: "namespace N {\n\
                            int f(int a, int b) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\ndecltype(N::f(1, 2)) v = 3;\n\
                        namespace N { int f(int, int = 10); }\n\
                        int main() { return (N::g() == 1 && v == 3) ? 0 : 1; }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1, 2)", 3)),
    },
    // F2 control: call to explicit specialization passing all arguments certifies.
    ControlCase {
        label: "explicit_spec_fn_all_args",
        source: "namespace N {\n\
                     template<class T> int ft(T, int = 10);\n\
                     template<class T> int ft(T a, int b) { return a + b; }\n\
                     template<> int ft(int a, int b) { return a + b; }\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::ft(1, 2); }\n",
        edited_prefix: "namespace N {\n\
                            template<class T> int ft(T a, int b) { return a + b; }\n\
                            template<> int ft(int a, int b) { return a + b; }\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::ft(1, 2); }\n\
                        int main() { return (N::g() == 1 && h() == 3) ? 0 : 1; }\n",
        target_name: "ft",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1, 2)", 3)),
    },
    // F2 control: variable template explicit specialization with all explicit args certifies.
    ControlCase {
        label: "explicit_spec_var_explicit_args",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int vt;\n\
                     template<class T, class U> const int vt = 1;\n\
                     template<> const int vt<int, int> = 2;\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n\
                     int h() { return N::vt<int, int>; }\n",
        edited_prefix: "namespace N {\n\
                            template<class T, class U> const int vt = 1;\n\
                            template<> const int vt<int, int> = 2;\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint h() { return N::vt<int, int>; }\n\
                        int main() { return (N::g() == 1 && h() == 2) ? 0 : 1; }\n",
        target_name: "vt",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: None,
    },
    // u1 control: class template with explicit arg certifies when default decl moves after.
    ControlCase {
        label: "empty_tmpl_args_explicit_control",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C { int v = 1; };\n\
                     C<int> x;\n\
                     /*P*/\n\
                     int g();\n\
                     }\n\
                     int N::g() { return 1; }\n",
        edited_prefix: "namespace N {\n\
                            template<class T> struct C { int v = 1; };\n\
                            C<int> x;\n\
                            template<class T = int> struct C;\n\
                            int g();\n\
                            }\n",
        main_tail: "\nint main() { return (N::g() == 1 && N::x.v == 1) ? 0 : 1; }\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
];

const R2_REFUSE_CASES: &[RefuseCase] = &[
    // F1: decltype in global variable type (move after + unplaced).
    RefuseCase {
        label: "f1_decltype_global_move_after",
        source: "namespace N {\n\
                     int f(int, int);\n\
                     int f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     decltype(N::f(1)) v = 0;\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     int f(int, int);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     decltype(N::f(1)) v = 0;\n\
                     namespace N { int f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: decltype in global variable type (remove-only).
    RefuseCase {
        label: "f1_decltype_global_remove_only",
        source: "namespace N {\n\
                     int f(int, int);\n\
                     int f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     decltype(N::f(1)) v = 0;\n",
        edited: "namespace N {\n\
                     int f(int, int);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     decltype(N::f(1)) v = 0;\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: array bound expression in variable type.
    RefuseCase {
        label: "f1_array_bound",
        source: "namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     constexpr int f(int, int = 1);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int arr[N::f(1)];\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int arr[N::f(1)];\n\
                     namespace N { constexpr int f(int, int = 1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: NTTP template argument expression in written type.
    RefuseCase {
        label: "f1_nttp_template_arg",
        source: "template<int K> struct X {};\n\
                     namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     constexpr int f(int, int = 1);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     X<N::f(1)> x;\n\
                     namespace N { /*P*/ }\n",
        edited: "template<int K> struct X {};\n\
                     namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     X<N::f(1)> x;\n\
                     namespace N { constexpr int f(int, int = 1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: noexcept expression in function type.
    RefuseCase {
        label: "f1_noexcept_fn_type",
        source: "namespace N {\n\
                     int f(int, int);\n\
                     int f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void k() noexcept(noexcept(N::f(1)));\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     int f(int, int);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void k() noexcept(noexcept(N::f(1)));\n\
                     namespace N { int f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: alias / typedef underlying type.
    RefuseCase {
        label: "f1_alias_decltype",
        source: "namespace N {\n\
                     int f(int, int);\n\
                     int f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     using T = decltype(N::f(1));\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     int f(int, int);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     using T = decltype(N::f(1));\n\
                     namespace N { int f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: non-type template parameter default argument.
    RefuseCase {
        label: "f1_tparam_default_expr",
        source: "namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     constexpr int f(int, int = 1);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<int I = N::f(1)> struct Y {};\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     template<int I = N::f(1)> struct Y {};\n\
                     namespace N { constexpr int f(int, int = 1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: local decltype variable inside function body.
    RefuseCase {
        label: "f1_local_decltype_in_body",
        source: "namespace N {\n\
                     int f(int, int);\n\
                     int f(int, int = 0);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void body() { decltype(N::f(1)) x = 0; (void)x; }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     int f(int, int);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void body() { decltype(N::f(1)) x = 0; (void)x; }\n\
                     namespace N { int f(int, int = 0); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F1: base specifier and using-declaration qualifier with NTTP call.
    RefuseCase {
        label: "f1_using_qualifier_nttp",
        source: "template<int K> struct Base { static constexpr int val = K; };\n\
                     namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     constexpr int f(int, int = 1);\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct D : Base<N::f(1)> { using Base<N::f(1)>::val; };\n\
                     namespace N { /*P*/ }\n",
        edited: "template<int K> struct Base { static constexpr int val = K; };\n\
                     namespace N {\n\
                     constexpr int f(int a, int b) { return a + b; }\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     struct D : Base<N::f(1)> { using Base<N::f(1)>::val; };\n\
                     namespace N { constexpr int f(int, int = 1); }\n",
        target_name: "f",
        target_nth: 1,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::f(1)", 3)),
    },
    // F2: call resolving to explicit specialization relying on primary fn default (remove-only).
    RefuseCase {
        label: "f2_explicit_spec_fn_default_remove_only",
        source: "namespace N {\n\
                     template<class T> void ft(T, int = 0);\n\
                     template<class T> void ft(T, int) {}\n\
                     template<> void ft(int, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        edited: "namespace N {\n\
                     template<class T> void ft(T, int) {}\n\
                     template<> void ft(int, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        target_name: "ft",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1)", 3)),
    },
    // F2: call resolving to explicit specialization relying on primary fn default (move after).
    RefuseCase {
        label: "f2_explicit_spec_fn_default_move_after",
        source: "namespace N {\n\
                     template<class T> void ft(T, int = 0);\n\
                     template<class T> void ft(T, int) {}\n\
                     template<> void ft(int, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n\
                     namespace N { /*P*/ }\n",
        edited: "namespace N {\n\
                     template<class T> void ft(T, int) {}\n\
                     template<> void ft(int, int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n\
                     namespace N { template<class T> void ft(T, int = 0); }\n",
        target_name: "ft",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: Some(("N::ft(1)", 3)),
    },
    // F2: call resolving to explicit specialization relying on primary template default arg.
    RefuseCase {
        label: "f2_explicit_spec_fn_tmpl_default",
        source: "namespace N {\n\
                     template<class T, class U = int> void ft(T);\n\
                     template<class T, class U> void ft(T) {}\n\
                     template<> void ft<int, int>(int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        edited: "namespace N {\n\
                     template<class T, class U> void ft(T) {}\n\
                     template<> void ft<int, int>(int) {}\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     void h() { N::ft(1); }\n",
        target_name: "ft",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: Some(("N::ft(1)", 3)),
    },
    // F2: variable template explicit specialization relying on primary template default arg.
    RefuseCase {
        label: "f2_explicit_spec_var_tmpl_default",
        source: "namespace N {\n\
                     template<class T, class U = int> extern const int vt;\n\
                     template<class T, class U> const int vt = 1;\n\
                     template<> const int vt<int, int> = 2;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int x = N::vt<int>;\n",
        edited: "namespace N {\n\
                     template<class T, class U> const int vt = 1;\n\
                     template<> const int vt<int, int> = 2;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n\
                     int x = N::vt<int>;\n",
        target_name: "vt",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: None,
    },
    // Empty template argument list `C<> x` with 1st C moved after x (placed + unplaced).
    RefuseCase {
        label: "empty_tmpl_args_move_after",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     C<> x;\n\
                     /*P*/\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T> struct C {};\n\
                     C<> x;\n\
                     template<class T = int> struct C;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: Some("N"),
        also_unplaced: true,
        expr_needle: None,
    },
    // Empty template argument list `C<> x` with 1st C removed.
    RefuseCase {
        label: "empty_tmpl_args_remove_only",
        source: "namespace N {\n\
                     template<class T = int> struct C;\n\
                     template<class T> struct C {};\n\
                     C<> x;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        edited: "namespace N {\n\
                     template<class T> struct C {};\n\
                     C<> x;\n\
                     void g();\n\
                     }\n\
                     void N::g() {}\n",
        target_name: "C",
        target_nth: 0,
        add_to_ns: None,
        also_unplaced: false,
        expr_needle: None,
    },
];

/// F1/F2 family & empty-template-arg reachability regressions (`[dcl.fct.default]/4`,
/// `[temp.param]/14`, `[temp.expl.spec]`): function defaults inside written types
/// and template arguments (decltype, array bounds, NTTP args, noexcept, aliases,
/// template-parameter defaults, locals, base/using qualifiers), calls/refs
/// resolving to explicit specializations relying on primary function or template
/// defaults, and `C<>` empty template-id default reachability all refuse and are
/// rejected by clang 19 and 22.
#[test]
fn wp4777_types_explicit_specs_and_empty_args_refuse() {
    let scratch = Scratch::new();
    for case in R2_REFUSE_CASES {
        run_refuse_case(&scratch, case);
    }
}

/// Zero-spurious-refusal controls (WP-4777): calls passing all arguments,
/// defaults satisfied by a kept earlier declaration, moves placing the
/// default-supplying declaration still before the call/template-id, moving a
/// defaultless redeclaration, and template-ids supplying or deducing all
/// template arguments certify across plain respell and all declarator forms,
/// and compile + run cleanly under both clang 19 and 22.
#[test]
fn wp4777_controls_certify_and_run() {
    let scratch = Scratch::new();
    for case in CONTROL_CASES {
        let file = scratch.write(&format!("wp4777-ctrl-{}.cpp", case.label), case.source);
        for compat in [19, 22] {
            parse_at_compat(&file, case.source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_lex_member(ast, n_decl, case.target_name, case.target_nth);
                let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let extra_expr = case.expr_needle.map(|(needle, delta)| {
                    let off = case.source.find(needle).unwrap() + delta;
                    row(fe, off, RefRole::Expr)
                });
                let remove_arr = [(n_ns, target)];
                let add_arr = case.add_to_ns.map(|dst| [(NsRef::Real(ns(ast, &[dst])), target)]);
                let cf = NsCounterfactual {
                    remove: &remove_arr,
                    add: add_arr.as_ref().map_or(&[][..], |a| &a[..]),
                    ..NsCounterfactual::NONE
                };

                let check_session = |session: &RequalSession<'_, '_>, tag: &str| {
                    let path = respell_admissible(session, def_id, 1, n_ns, false)
                        .unwrap_or_else(|r| panic!("{} {tag} plain N::g: {r:?}", case.label));
                    assert_eq!(spell(ast, &path, false), "N::");
                    if tag != "unplaced"
                        && let Some(expr_id) = extra_expr
                    {
                        let epath = respell_admissible(session, expr_id, 1, n_ns, false)
                            .unwrap_or_else(|r| panic!("{} {tag} expr: {r:?}", case.label));
                        assert_eq!(spell(ast, &epath, false), "N::");
                    }
                    let def_line_start = case.source.find("int N::g()").unwrap();
                    let def_line_end =
                        def_line_start + case.source[def_line_start..].find('\n').unwrap();
                    for form in FORMS {
                        let edit =
                            respell_namespace_declarator_admissible(session, def_id, 1, n_ns, form)
                                .unwrap_or_else(|r| panic!("{} {tag} {form:?}: {r:?}", case.label));
                        let edits = apply_declarator_form(fe, case.source, &edit, form, "N::g", 3);
                        let rewritten_full = apply_edits(case.source, edits);
                        let delta = rewritten_full.len() as isize - case.source.len() as isize;
                        let new_end = (def_line_end as isize + delta) as usize;
                        let rewritten_def = &rewritten_full[def_line_start..new_end];
                        let program =
                            format!("{}{rewritten_def}{}", case.edited_prefix, case.main_tail);
                        clang_compile_and_run(
                            &scratch,
                            &format!("{}-{tag}-{form:?}", case.label),
                            &program,
                            compat,
                        );
                    }
                };

                if let Some(paste_off) = case.source.find("/*P*/")
                    && case.add_to_ns.is_some()
                {
                    let paste_loc =
                        fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                    let places = [(target, paste_loc)];
                    let session = RequalSession::with_placements(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &cf,
                        &places,
                    )
                    .unwrap_or_else(|r| panic!("{}: with_placements {r:?}", case.label));
                    check_session(&session, "placed");
                } else {
                    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                    check_session(&session, "remove");
                }
                if case.also_unplaced {
                    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                    check_session(&session, "unplaced");
                }
            });
        }
    }
}
