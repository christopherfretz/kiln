//! WP-5164: rename of a namespace below the top level (`outer::legacy` to
//! `outer::acme`). The split projection takes the renamed namespace as its
//! root at any depth, and a spelling can be proposed by the caller, so a
//! name stays as short as its scope allows (`acme::f16` inside `outer`).

use kiln_ast::names::DeclName;
use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    AddedUsingDirective, BoundarySide, OpeningWrapSegment, RenameRuleRefusal, RequalSession,
    SplitSegmentRefusal, SplitSide, projected_respell_target, rename_rule_plan, respell_admissible,
    respell_admissible_projected, respell_admissible_written,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, plus: usize) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle}")) + plus;
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

/// The row of `role` whose name token starts at the `^` in `spelled`, or
/// after its last `::`, in the first occurrence of `spelled` in `src`.
fn row_at(fe: &FrontEnd<'_, '_>, src: &str, spelled: &str, role: RefRole) -> WrittenRefId {
    let plus = spelled.find('^').unwrap_or_else(|| spelled.rfind("::").map_or(0, |i| i + 2));
    let spelled = &spelled.replace('^', "");
    let loc = at(fe, src, spelled, plus);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {spelled}"))
}

/// The namespace named by `path` from the translation unit; `""` steps
/// into an unnamed namespace.
fn namespace(fe: &FrontEnd<'_, '_>, path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let mut ns = ast.tu;
    for name in path {
        ns = if name.is_empty() {
            ast.namespace_defs()
                .find(|d| {
                    d.name.is_none()
                        && ast.decls.get(d.decl).ctx().map(|c| ast.primary_context(c)) == Some(ns)
                })
                .map(|d| ast.primary_context(d.decl))
                .expect("unnamed namespace")
        } else {
            let found = ast
                .lookup_local(ns, DeclName::ident(ast.symbols().intern(name)))
                .iter()
                .next()
                .unwrap_or_else(|| panic!("missing namespace {name}"));
            ast.primary_context(found)
        };
    }
    ns
}

/// Every opening of `root` moves whole: the rename `root` to `new`.
fn renamed<'a>(
    fe: &'a FrontEnd<'_, '_>,
    root: &[&str],
    new: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, root);
    let openings: Vec<_> = ast
        .namespace_defs()
        .filter(|d| ast.primary_context(d.decl) == root)
        .map(|d| d.decl)
        .collect();
    let segments: Vec<_> = openings
        .iter()
        .map(|&opening| OpeningWrapSegment {
            opening,
            start: None,
            end: None,
            side: SplitSide::Moved,
        })
        .collect();
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &openings,
        &segments,
        ast.symbols().intern(new),
        &[],
    )
}

/// The one opening of `root` cut at `cut`: the text before it stays, the
/// text from it on moves to `new`.
fn divided<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    root: &[&str],
    cut: &str,
    new: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, root);
    let opening =
        ast.namespace_defs().find(|d| ast.primary_context(d.decl) == root).expect("opening").decl;
    let cut = at(fe, src, cut, 0);
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments =
        [seg(None, Some(cut), SplitSide::Retained), seg(Some(cut), None, SplitSide::Moved)];
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[opening],
        &segments,
        ast.symbols().intern(new),
        &[],
    )
}

fn syms(fe: &FrontEnd<'_, '_>, spelling: &str) -> (Vec<Symbol>, bool) {
    let rooted = spelling.starts_with("::");
    let path = spelling
        .trim_start_matches("::")
        .split("::")
        .filter(|s| !s.is_empty())
        .map(|n| fe.ast.symbols().intern(n))
        .collect();
    (path, rooted)
}

/// The answer for writing `spelling` in place of the first `replaced`
/// qualifier components of `row`. `"="` asks for the spelling as written
/// and `"*"` / `"::*"` for the target's whole path.
fn ask(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    spelling: &str,
) -> String {
    let show = |r: Result<Vec<Symbol>, RequalReason>| match r {
        Ok(path) => {
            let names: Vec<_> = path.iter().map(|s| fe.ast.symbols().as_str(*s)).collect();
            format!("ok {}", names.join("::"))
        }
        Err(reason) => format!("{reason:?}"),
    };
    match spelling {
        "=" => show(respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false)),
        "*" => show(respell_admissible_projected(session, row, replaced, false)),
        "::*" => show(respell_admissible_projected(session, row, replaced, true)),
        _ => {
            let (path, rooted) = syms(fe, spelling);
            let target = match projected_respell_target(session, row, replaced) {
                Ok(target) => target,
                Err(reason) => return format!("target {reason:?}"),
            };
            show(
                respell_admissible_written(session, row, replaced, target, &path, rooted)
                    .map(|()| path),
            )
        }
    }
}

type Query<'q> = (&'q str, RefRole, u8, &'q str, &'q str);

#[test]
fn rejects_invalid_nested_roots_before_projecting_openings() {
    let src = "namespace outer { inline namespace v {} namespace {} }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let new_name = fe.ast.symbols().intern("replacement");
            for root in [
                namespace(fe, &["outer", "v"]),
                namespace(fe, &["outer", ""]),
                fe.ast.decls.next_id(),
            ] {
                let refusal = RequalSession::with_nested_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    root,
                    &[],
                    &[],
                    new_name,
                    &[],
                )
                .unwrap_err();
                assert_eq!(refusal.reason, RequalReason::UnsupportedForm);
                assert_eq!(refusal.decl, Some(root));
            }
        });
    }
}

/// Runs `queries` (`(spelled, role, replaced, spelling, expected)`) in the
/// session `build` gives, for both dialect baselines.
fn check(
    src: &str,
    build: impl for<'a> Fn(
        &'a FrontEnd<'_, '_>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal>
    + Send
    + Sync,
    queries: &[Query<'_>],
) {
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = build(fe).unwrap_or_else(|refusal| panic!("{compat}: {refusal:?}"));
            let mut wrong = Vec::new();
            for &(spelled, role, replaced, spelling, expected) in queries {
                let row = row_at(fe, src, spelled, role);
                let got = ask(fe, &session, row, replaced, spelling);
                if got != expected {
                    wrong.push(format!(
                        "{compat}: {spelled} [{role:?}] -> {spelling}: {got}, expected {expected}"
                    ));
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        });
    }
}

/// `build` refuses the session with `reason`.
fn refused(
    src: &str,
    build: impl for<'a> Fn(
        &'a FrontEnd<'_, '_>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal>
    + Send
    + Sync,
    reason: RequalReason,
) {
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| match build(fe) {
            Ok(_) => panic!("{compat}: session built"),
            Err(refusal) => assert_eq!(refusal.reason, reason, "{compat}: {refusal:?}"),
        });
    }
}

/// Clang compiles and runs `program` (or rejects it with `error`).
fn oracle(program: &str, error: Option<&str>) {
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, program, error);
    }
}

use RefRole::{Elaborated, Expr, NamespaceAlias, Redecl, SpecTarget, UsingDecl, UsingDirective};
use RequalReason as R;

const EXAMPLE: &str = "namespace outer { namespace legacy { int f16() { return 16; } } \
     int u() { return legacy::f16(); } }\n\
     int g() { return outer::legacy::f16(); }\n\
     int main() { return !(outer::u() == 16 && g() == 16); }\n";

#[test]
fn nested_rename_spells_short_inside_and_qualified_outside() {
    check(
        EXAMPLE,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return legacy::f16", Expr, 1, "outer::acme", "ok outer::acme"),
            ("return legacy::f16", Expr, 1, "*", "ok outer::acme"),
            ("return legacy::f16", Expr, 1, "::*", "ok outer::acme"),
            ("outer::legacy::f16", Expr, 2, "=", "QualifierUnstable"),
            ("outer::legacy::f16", Expr, 2, "outer::acme", "ok outer::acme"),
            ("outer::legacy::f16", Expr, 2, "::outer::acme", "ok outer::acme"),
            // `acme` is a member of `outer`: it is not found from outside.
            ("outer::legacy::f16", Expr, 2, "acme", "QualifierUnstable"),
        ],
    );
    let edited = EXAMPLE
        .replace("namespace legacy", "namespace acme")
        .replace("return legacy::f16", "return acme::f16")
        .replace("outer::legacy::f16", "outer::acme::f16");
    oracle(&edited, None);
    oracle(&edited.replace("outer::acme::f16", "acme::f16"), Some("undeclared identifier 'acme'"));
}

#[test]
fn new_name_must_be_new_in_the_enclosing_namespace() {
    // `namespace acme {` in `outer` would reopen these (or collide).
    for existing in [
        "namespace acme { int other(); }",
        "inline namespace v1 { namespace acme { int other(); } }",
        "int acme;",
    ] {
        let src = format!(
            "namespace outer {{ {existing} namespace legacy {{ int f16(); }} \
             int u() {{ return legacy::f16(); }} }}\n"
        );
        refused(&src, |fe| renamed(fe, &["outer", "legacy"], "acme"), R::QualifierUnstable);
    }
    oracle(
        "namespace outer { inline namespace v1 { namespace acme { int other(); } } \
         namespace acme { int f16() { return 16; } } }\n\
         int main() { return !(outer::v1::acme::f16() == 16); }\n",
        None,
    );
}

const GLOBAL_ACME: &str = "namespace acme { int f16() { return 1; } }\n\
     namespace outer { int early() { return acme::f16(); }\n\
     namespace legacy { int f16() { return 16; } }\n\
     int u() { return legacy::f16(); }\n\
     int late() { return acme ::f16(); } }\n\
     int main() { return !(outer::early() == 1 && outer::u() == 16 && outer::late() == 1); }\n";

#[test]
fn an_outer_namespace_of_the_new_name_is_hidden_after_the_opening() {
    check(
        GLOBAL_ACME,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            // Before the renamed opening `acme` still names `::acme`.
            ("return acme::f16", Expr, 1, "=", "ok "),
            // After it `outer::acme` hides `::acme`.
            ("return acme ::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return acme ::f16", Expr, 1, "::acme", "ok acme"),
        ],
    );
    let edited = GLOBAL_ACME
        .replace("namespace legacy", "namespace acme")
        .replace("return legacy::f16", "return acme::f16");
    // As written, `late` now calls the renamed function.
    oracle(&edited.replace("outer::late() == 1", "outer::late() == 16"), None);
    oracle(&edited.replace("return acme ::f16", "return ::acme::f16"), None);
}

const NEARER_ACME: &str = "namespace outer { namespace legacy { int f16() { return 16; } }\n\
     namespace inner { namespace acme { int f16() { return 2; } }\n\
     int w() { return legacy::f16(); } } }\n\
     int main() { return !(outer::inner::w() == 16); }\n";

#[test]
fn a_nearer_namespace_of_the_new_name_needs_the_longer_spelling() {
    check(
        NEARER_ACME,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::acme", "ok outer::acme"),
        ],
    );
    let edited = NEARER_ACME.replace("namespace legacy", "namespace acme");
    oracle(&edited.replace("return legacy::f16", "return outer::acme::f16"), None);
    oracle(
        &edited
            .replace("return legacy::f16", "return acme::f16")
            .replace("outer::inner::w() == 16", "outer::inner::w() == 2"),
        None,
    );
}

const INLINE_PARENT: &str = "namespace outer { inline namespace v1 { \
     namespace legacy { int f16() { return 16; } } }\n\
     int u() { return legacy::f16(); } }\n\
     int g() { return outer::legacy::f16(); }\n\
     int h() { return outer::v1::legacy::f16(); }\n\
     int main() { return !(outer::u() == 16 && g() == 16 && h() == 16); }\n";

#[test]
fn an_inline_enclosing_namespace_keeps_the_written_depth() {
    check(
        INLINE_PARENT,
        |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return outer::legacy::f16", Expr, 2, "outer::acme", "ok outer::acme"),
            ("return outer::legacy::f16", Expr, 2, "*", "ok outer::v1::acme"),
            ("outer::v1::legacy::f16", Expr, 3, "outer::v1::acme", "ok outer::v1::acme"),
        ],
    );
    oracle(&INLINE_PARENT.replace("legacy", "acme"), None);
}

#[test]
fn an_inline_set_member_of_the_new_name_makes_the_short_spelling_ambiguous() {
    // `outer::acme` and the new `outer::v1::acme` are both found in `outer`.
    let src = "namespace outer { namespace acme { int a() { return 1; } }\n\
         inline namespace v1 { namespace legacy { int f16() { return 16; } } }\n\
         int u() { return legacy::f16(); } int k() { return acme ::a(); } }\n\
         int main() { return !(outer::u() == 16); }\n";
    check(
        src,
        |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::v1::acme", "ok outer::v1::acme"),
            // After the renamed opening no spelling names `outer::acme` itself.
            ("return acme ::a", Expr, 1, "=", "QualifierUnstable"),
            ("return acme ::a", Expr, 1, "::*", "QualifierUnstable"),
        ],
    );
    let edited = src.replace("namespace legacy", "namespace acme");
    let without_k = edited.replace("int k() { return acme ::a(); }", "");
    oracle(&without_k.replace("return legacy::f16", "return outer::v1::acme::f16"), None);
    oracle(&without_k.replace("return legacy::f16", "return acme::f16"), Some("ambiguous"));
    oracle(&without_k.replace("return legacy::f16", "return outer::acme::f16"), Some("ambiguous"));
    oracle(
        &edited
            .replace("return legacy::f16", "return outer::v1::acme::f16")
            .replace("return acme ::a", "return ::outer::acme::a"),
        Some("ambiguous"),
    );
}

#[test]
fn an_inline_root_is_refused() {
    let src = "namespace outer { inline namespace legacy { int f16(); } \
         int u() { return legacy::f16(); } }\n";
    refused(src, |fe| renamed(fe, &["outer", "legacy"], "acme"), R::UnsupportedForm);
}

const UNNAMED_PARENT: &str = "namespace { namespace legacy { int f16() { return 16; } } \
     int u() { return legacy::f16(); } }\n\
     int g() { return legacy::f16(); }\n\
     int main() { return !(u() == 16 && g() == 16); }\n";

#[test]
fn a_root_in_an_unnamed_namespace_has_only_the_short_spellings() {
    check(
        UNNAMED_PARENT,
        |fe| renamed(fe, &["", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return legacy::f16", Expr, 1, "*", "UnsupportedForm"),
            ("{ return legacy::f16(); }\nint main", Expr, 1, "acme", "ok acme"),
        ],
    );
    oracle(&UNNAMED_PARENT.replace("legacy", "acme"), None);
}

const NESTED_DEFINITION: &str = "namespace outer::legacy { int f16() { return 16; } }\n\
     namespace outer { namespace legacy { int f17() { return 17; } } }\n\
     namespace outer::legacy::detail { int d() { return 5; } }\n\
     namespace outer { int u() { return legacy::f16() + legacy::f17() + legacy::detail::d(); } }\n\
     int main() { return !(outer::u() == 38); }\n";

#[test]
fn every_opening_form_of_the_root_renames_its_own_token() {
    check(
        NESTED_DEFINITION,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("legacy::f16()", Expr, 1, "acme", "ok acme"),
            ("legacy::f17()", Expr, 1, "acme", "ok acme"),
            ("legacy::detail::d()", Expr, 2, "acme::detail", "ok acme::detail"),
            ("legacy::detail::d()", Expr, 2, "*", "ok outer::acme::detail"),
        ],
    );
    oracle(&NESTED_DEFINITION.replace("legacy", "acme"), None);
}

#[test]
fn a_root_opening_through_an_omitted_inline_parent_is_refused() {
    let src = "namespace outer { inline namespace v1 { namespace legacy { int a(); } } \
         namespace legacy { int b(); } }\n";
    refused(src, |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"), R::NoEvidence);
}

#[test]
fn a_root_header_from_a_macro_is_refused() {
    let src = "#define OPEN namespace legacy {\n\
         namespace outer { OPEN int f16(); } int u() { return legacy::f16(); } }\n";
    refused(src, |fe| renamed(fe, &["outer", "legacy"], "acme"), R::InsideMacroInvocation);
}

const NAMES_OF_THE_ROOT: &str = "namespace outer { namespace legacy { int f16() { return 16; } }\n\
     namespace user { using namespace legacy; int a() { return f16(); } }\n\
     namespace L1 = legacy;\n\
     int b() { return L1::f16(); }\n\
     namespace pick { using legacy::f16; int c() { return f16(); } } }\n\
     namespace L = outer::legacy;\n\
     namespace all { using namespace outer::legacy; int d() { return f16(); } }\n\
     namespace one { using outer::legacy::f16; int e() { return f16(); } }\n\
     int main() { return !(outer::user::a() + outer::b() + outer::pick::c() + L::f16() \
     + all::d() + one::e() == 96); }\n";

#[test]
fn directives_aliases_and_using_declarations_follow_the_rename() {
    check(
        NAMES_OF_THE_ROOT,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("using namespace ^legacy;", UsingDirective, 1, "=", "QualifierUnstable"),
            ("using namespace ^legacy;", UsingDirective, 1, "acme", "ok acme"),
            ("using namespace ^legacy;", UsingDirective, 1, "*", "ok outer::acme"),
            ("int a() { return ^f16()", Expr, 0, "=", "ok "),
            ("L1 = ^legacy", NamespaceAlias, 1, "acme", "ok acme"),
            ("return L1::f16", Expr, 1, "=", "ok "),
            ("using legacy::f16", UsingDecl, 1, "acme", "ok acme"),
            ("using namespace outer::legacy", UsingDirective, 2, "outer::acme", "ok outer::acme"),
            ("using namespace outer::legacy", UsingDirective, 2, "acme", "QualifierUnstable"),
            ("L = outer::legacy", NamespaceAlias, 2, "outer::acme", "ok outer::acme"),
            ("using outer::legacy::f16", UsingDecl, 2, "outer::acme", "ok outer::acme"),
            ("L::f16()", Expr, 1, "=", "ok "),
        ],
    );
    oracle(&NAMES_OF_THE_ROOT.replace("legacy", "acme"), None);
}

const DIVIDED: &str = "namespace outer { namespace legacy { int keep() { return 1; }\n\
     int move() { return keep() + 1; } }\n\
     int u() { return legacy::keep() + legacy::move(); } }\n\
     int main() { return !(outer::u() == 3); }\n";

#[test]
fn a_nested_root_divides_at_a_cut() {
    check(
        DIVIDED,
        |fe| divided(fe, DIVIDED, &["outer", "legacy"], "int move", "acme"),
        &[
            ("legacy::keep()", Expr, 1, "=", "ok "),
            ("legacy::move()", Expr, 1, "=", "QualifierUnstable"),
            ("legacy::move()", Expr, 1, "acme", "ok acme"),
            ("return ^keep()", Expr, 0, "=", "QualifierUnstable"),
        ],
    );
    oracle(
        &DIVIDED
            .replace(
                "int move() { return keep()",
                "} namespace acme { int move() { return legacy::keep()",
            )
            .replace("legacy::move()", "acme::move()"),
        None,
    );
}

const DIVIDED_GROUP: &str = "namespace outer::legacy { int keep() { return 1; }\n\
     int move() { return 2; } }\n\
     int main() { return !(outer::legacy::keep() + outer::legacy::move() == 3); }\n";

#[test]
fn a_cut_in_a_shared_brace_group_reopens_the_enclosing_components() {
    check(
        DIVIDED_GROUP,
        |fe| divided(fe, DIVIDED_GROUP, &["outer", "legacy"], "int move", "acme"),
        &[
            ("outer::legacy::keep()", Expr, 2, "=", "ok "),
            ("outer::legacy::move()", Expr, 2, "outer::acme", "ok outer::acme"),
        ],
    );
    oracle(
        &DIVIDED_GROUP
            .replace("int move()", "} namespace outer::acme { int move()")
            .replace("outer::legacy::move()", "outer::acme::move()"),
        None,
    );
}

const OUT_OF_LINE: &str = "namespace outer { namespace legacy { int f16(); int f17(); \
     struct S { int m(); }; template<class T> int ft(T); }\n\
     int legacy::f17() { return 17; } }\n\
     int outer::legacy::f16() { return 16; }\n\
     int outer::legacy::S::m() { return 1; }\n\
     template<> int outer::legacy::ft<int>(int) { return 4; }\n\
     struct Friend { friend int outer::legacy::f16(); };\n\
     int main() { outer::legacy::S s; return !(outer::legacy::f16() + outer::legacy::f17()\n\
         + s.m() + outer::legacy::ft(1) == 38); }\n";

const INNER_COMPONENT: &str = "namespace top { namespace a { int keep() { return 1; }\n\
     namespace legacy { int f() { return 2; } }\n\
     }\n\
     int u() { return a::keep() + a::legacy::f(); } }\n\
     int main() { return !(top::u() == 3); }\n";

/// `top::a::legacy` to `top::b::legacy`: the root is `top::a`, and the
/// opening of `legacy` is the moved segment of it.
fn inner_component<'a>(
    fe: &'a FrontEnd<'_, '_>,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let from = syms(fe, "top::a::legacy").0;
    let to = syms(fe, "top::b::legacy").0;
    let plan = rename_rule_plan(ast, fe.sm, &from, &to).unwrap();
    assert_eq!(plan.root, namespace(fe, &["top", "a"]));
    let moved = "namespace legacy { int f() { return 2; } }";
    let (lo, hi) = (at(fe, INNER_COMPONENT, moved, 0), at(fe, INNER_COMPONENT, moved, moved.len()));
    let &[opening] = plan.edited_openings.as_slice() else { panic!("{plan:?}") };
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    assert_eq!(
        plan.segments,
        [
            seg(None, Some(lo), SplitSide::Retained),
            seg(Some(lo), Some(hi), SplitSide::Moved),
            seg(Some(hi), None, SplitSide::Retained),
        ]
    );
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        plan.root,
        &plan.edited_openings,
        &plan.segments,
        plan.new_name,
        &[],
    )
}

#[test]
fn a_renamed_inner_component_divides_its_namespace() {
    check(
        INNER_COMPONENT,
        inner_component,
        &[
            ("a::keep()", Expr, 1, "=", "ok "),
            ("a::legacy::f()", Expr, 2, "=", "QualifierUnstable"),
            ("a::legacy::f()", Expr, 2, "b::legacy", "ok b::legacy"),
            ("a::legacy::f()", Expr, 2, "*", "ok top::b::legacy"),
        ],
    );
    oracle(
        &INNER_COMPONENT
            .replace("namespace legacy {", "} namespace b { namespace legacy {")
            .replace("return 2; } }\n", "return 2; } }\n} namespace a {\n")
            .replace("a::legacy::f()", "b::legacy::f()"),
        None,
    );
}

const ADDED: &str = "namespace outer { namespace legacy { int keep() { return 1; }\n\
     int move() { return keep() + 1; } }\n\
     int u() { return legacy::move(); } }\n\
     int main() { return !(outer::u() == 2); }\n";

/// The first part of `outer::legacy` moves to `outer::acme`; the part that
/// stays starts with `using namespace acme;`.
fn added<'a>(fe: &'a FrontEnd<'_, '_>) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    added_after_cut(fe, ADDED, "int move")
}

fn added_after_cut<'a>(
    fe: &'a FrontEnd<'_, '_>,
    source: &str,
    marker: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, &["outer", "legacy"]);
    let opening =
        ast.namespace_defs().find(|d| ast.primary_context(d.decl) == root).expect("opening").decl;
    let cut = at(fe, source, marker, 0);
    let site = at(fe, source, "int move", 0);
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments =
        [seg(None, Some(cut), SplitSide::Moved), seg(Some(cut), None, SplitSide::Retained)];
    let acme = ast.symbols().intern("acme");
    let target = [ast.symbols().intern("outer"), acme];
    let directive = AddedUsingDirective {
        at: site,
        written: &[acme],
        rooted: false,
        target: &target,
        at_boundary: (site == cut).then_some(BoundarySide::StartsSegment),
    };
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[opening],
        &segments,
        acme,
        &[directive],
    )
}

#[test]
fn an_added_directive_nominates_the_sibling_by_its_short_name() {
    check(
        ADDED,
        added,
        &[("return ^keep()", Expr, 0, "=", "ok "), ("legacy::move()", Expr, 1, "=", "ok ")],
    );
    oracle(
        &ADDED
            .replace("namespace legacy {", "namespace acme {")
            .replace("int move()", "} namespace legacy { using namespace acme; int move()"),
        None,
    );
}

#[test]
fn a_nearer_namespace_can_hide_an_added_directives_nominee() {
    let src =
        ADDED.replace("int move()", "namespace acme { int keep() { return 20; } }\nint move()");
    refused(&src, |fe| added_after_cut(fe, &src, "namespace acme"), R::DirectiveNomination);
    let edited = src
        .replace("namespace legacy {", "namespace acme {")
        .replace(
            "namespace acme { int keep() { return 20;",
            "} namespace legacy {\nnamespace acme { int keep() { return 20;",
        )
        .replace("int move()", "using namespace outer::acme;\nint move()");
    oracle(&edited, None);
    oracle(
        &edited
            .replace("using namespace outer::acme", "using namespace acme")
            .replace("outer::u() == 2", "outer::u() == 21"),
        None,
    );
}

const UNHIDDEN: &str = "namespace legacy { int f16() { return 1; } }\n\
     namespace outer { namespace legacy { int f16() { return 16; } }\n\
     int u() { return legacy::f16(); } }\n\
     int main() { return !(outer::u() == 16); }\n";

#[test]
fn the_old_name_can_uncover_an_outer_namespace() {
    // Left as written, `legacy::f16` compiles and calls `::legacy::f16`.
    check(
        UNHIDDEN,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
        ],
    );
    let edited =
        UNHIDDEN.replace("namespace outer { namespace legacy", "namespace outer { namespace acme");
    oracle(&edited.replace("outer::u() == 16", "outer::u() == 1"), None);
    oracle(&edited.replace("return legacy::f16", "return acme::f16"), None);
}

const UNNAMED_SIBLING: &str = "namespace acme { int f16() { return 1; } }\n\
     namespace { namespace legacy { int f16() { return 16; } } }\n\
     int g() { return legacy::f16(); }\n\
     int main() { return !(g() == 16); }\n";

#[test]
fn a_root_in_an_unnamed_namespace_can_collide_with_the_enclosing_one() {
    // `acme` then names `::acme` and the unnamed namespace's `acme`.
    check(
        UNNAMED_SIBLING,
        |fe| renamed(fe, &["", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "::acme", "QualifierUnstable"),
        ],
    );
    oracle(&UNNAMED_SIBLING.replace("legacy", "acme"), Some("ambiguous"));
}

#[test]
fn a_declarator_outside_the_root_openings_follows_its_owner() {
    check(
        OUT_OF_LINE,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("int legacy::^f17", Redecl, 1, "acme", "ok acme"),
            ("int legacy::^f17", Redecl, 1, "*", "ok outer::acme"),
            ("int legacy::^f17", Redecl, 1, "legacy", "QualifierUnstable"),
            ("int outer::legacy::^f16", Redecl, 2, "outer::acme", "ok outer::acme"),
            ("int outer::legacy::^f16", Redecl, 2, "acme", "QualifierUnstable"),
            ("int outer::legacy::^ft", SpecTarget, 2, "outer::acme", "ok outer::acme"),
            ("friend int outer::legacy::^f16", Elaborated, 2, "outer::acme", "ok outer::acme"),
        ],
    );
    for compat in ["19", "22"] {
        Sources::new("", OUT_OF_LINE).check(compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let moved = row_at(fe, OUT_OF_LINE, "int outer::legacy::^f16", Redecl);
            let target = session.projected_ref_owner(moved).unwrap();
            let member = row_at(fe, OUT_OF_LINE, "int outer::legacy::S::^m", Redecl);
            let (path, rooted) = syms(fe, "::outer::acme");
            assert_eq!(
                respell_admissible_written(&session, member, 2, target, &path, rooted),
                Ok(())
            );
            let (short, rooted) = syms(fe, "acme");
            assert_eq!(
                respell_admissible_written(&session, member, 2, target, &short, rooted),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
    let edited = OUT_OF_LINE
        .replace("namespace legacy {", "namespace acme {")
        .replace("legacy::", "acme::")
        .replace("int outer::acme::S::m", "int ::outer::acme::S::m");
    oracle(&edited, None);
    oracle(&edited.replace("int acme::f17()", "int legacy::f17()"), Some("legacy"));
    oracle(&edited.replace("int outer::acme::f16()", "int acme::f16()"), Some("acme"));
}

#[test]
fn a_retained_opening_cannot_define_a_member_of_the_moved_namespace() {
    let src = "namespace outer { namespace legacy { int stay();\n\
        namespace sub { int deep(); } }\n\
        namespace legacy { int sub::deep() { return 7; } } }\n\
        int main() { return outer::legacy::sub::deep() != 7; }\n";
    check(
        src,
        |fe| divided(fe, src, &["outer", "legacy"], "namespace sub", "acme"),
        &[
            ("int sub::^deep", Redecl, 1, "=", "QualifierUnstable"),
            ("int sub::^deep", Redecl, 1, "outer::acme::sub", "QualifierUnstable"),
        ],
    );
    let edited = src
        .replace("namespace sub {", "} namespace acme { namespace sub {")
        .replace("int sub::deep()", "int outer::acme::sub::deep()")
        .replace("return outer::legacy::sub::deep", "return outer::acme::sub::deep");
    oracle(&edited, Some("does not enclose namespace"));
    oracle(
        &edited.replace("namespace legacy { int outer::acme::sub", "namespace acme { int sub"),
        None,
    );
}

#[test]
fn an_alias_follows_a_top_level_rename() {
    let src = "namespace legacy { int f16() { return 16; } }\nnamespace L = legacy;\n\
         int main() { return !(L::f16() == 16); }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let acme = fe.ast.symbols().intern("acme");
            let op = opening(fe, "main.cpp", "legacy");
            let pp = fe.pp.record().unwrap();
            let s =
                RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[op], acme, &[]).unwrap();
            let alias = row_at(fe, src, "L = ^legacy", NamespaceAlias);
            assert_eq!(ask(fe, &s, alias, 1, "*"), "ok acme");
            assert_eq!(ask(fe, &s, row_at(fe, src, "L::f16", Expr), 1, "="), "ok ");
        });
    }
    oracle(&src.replace("legacy", "acme"), None);
}

#[test]
fn the_whole_namespace_counterfactual_agrees_on_the_full_path() {
    let src = EXAMPLE;
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let sym = |n: &str| ast.symbols().intern(n);
            let legacy = opening(fe, "main.cpp", "legacy");
            let target = NsRef::Real(ast.primary_context(legacy));
            let rows = [
                (row_at(fe, src, "return legacy::f16", Expr), 1),
                (row_at(fe, src, "outer::legacy::f16", Expr), 2),
            ];
            for (path, expected) in [
                (vec![sym("outer"), sym("acme")], Ok(vec![sym("outer"), sym("acme")])),
                (
                    vec![sym("outer"), sym("wrap"), sym("legacy")],
                    Ok(vec![sym("outer"), sym("wrap"), sym("legacy")]),
                ),
                (vec![sym("other"), sym("legacy")], Err(R::NoEvidence)),
                (vec![sym("legacy")], Err(R::NoEvidence)),
            ] {
                let cf = NsCounterfactual { rename_ns: &[(legacy, &path)], ..Default::default() };
                let whole = RequalSession::new(ast, fe.sm, pp, &cf);
                for (row, replaced) in rows {
                    for rooted in [false, true] {
                        assert_eq!(
                            respell_admissible(&whole, row, replaced, target, rooted),
                            expected
                        );
                    }
                }
            }
            let split = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            for (row, replaced) in rows {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible_projected(&split, row, replaced, rooted),
                        Ok(vec![sym("outer"), sym("acme")])
                    );
                }
            }
        });
    }
}

#[test]
fn whole_rule_resolves_an_implicit_inline_component() {
    let src = "namespace top { inline namespace v { namespace legacy { int f(){return 3;} } } }\n\
               namespace top::v::legacy { int g(){return f();} }\n\
               int main(){return top::legacy::g()-3;}";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let plan = |from, to| {
                rename_rule_plan(fe.ast, fe.sm, &syms(fe, from).0, &syms(fe, to).0).unwrap()
            };
            let short = plan("top::legacy", "top::acme");
            assert_eq!(short, plan("top::v::legacy", "top::v::acme"));
            assert_eq!(short.root, namespace(fe, &["top", "v", "legacy"]));
            assert_eq!(short.edited_openings.len(), 2);
            assert!(
                short
                    .segments
                    .iter()
                    .all(|s| s.start.is_none() && s.end.is_none() && s.side == SplitSide::Moved)
            );
            let session = RequalSession::with_nested_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                short.root,
                &short.edited_openings,
                &short.segments,
                short.new_name,
                &[],
            )
            .unwrap();
            let call = row_at(fe, src, "top::legacy::g()", Expr);
            assert_eq!(ask(fe, &session, call, 2, "top::acme"), "ok top::acme");
            assert_eq!(ask(fe, &session, call, 0, "="), "QualifierUnstable");
        });
    }
    oracle(&src.replace("legacy", "acme"), None);
}

#[test]
fn earlier_component_plan_joins_adjacent_openings_below_inline_parent() {
    let src = "namespace top { inline namespace v { namespace a {\n\
               int stay() { return 1; }\n\
               namespace legacy { int f() { return 2; } }\n\
               namespace legacy { int g() { return f() + 2; } }\n\
               int kept() { return 5; }\n\
               } } }\n\
               int main() {\n\
               return !(top::a::stay() == 1 && top::a::legacy::g() == 4 && top::a::kept() == 5);\n\
               }\n";
    check(
        src,
        |fe| {
            let plan = |from, to| {
                rename_rule_plan(fe.ast, fe.sm, &syms(fe, from).0, &syms(fe, to).0).unwrap()
            };
            let chosen = plan("top::a::legacy", "top::b::legacy");
            assert_eq!(chosen, plan("top::v::a::legacy", "top::v::b::legacy"));
            assert_eq!(chosen.root, namespace(fe, &["top", "v", "a"]));
            assert_eq!(chosen.edited_openings.len(), 1);
            assert_eq!(
                chosen.segments.iter().map(|s| s.side).collect::<Vec<_>>(),
                [SplitSide::Retained, SplitSide::Moved, SplitSide::Retained],
            );
            RequalSession::with_nested_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                chosen.root,
                &chosen.edited_openings,
                &chosen.segments,
                chosen.new_name,
                &[],
            )
        },
        &[
            ("top::a::stay", Expr, 0, "=", "ok "),
            ("top::a::legacy::g", Expr, 3, "top::b::legacy", "ok top::b::legacy"),
            ("top::a::legacy::g", Expr, 0, "=", "QualifierUnstable"),
            ("top::a::kept", Expr, 0, "=", "ok "),
        ],
    );
    let split = src
        .replace("namespace legacy { int f", "} namespace b { namespace legacy { int f")
        .replace("int kept()", "} namespace a { int kept()");
    oracle(&split.replace("top::a::legacy", "top::b::legacy"), None);
    oracle(&split, Some("no member named 'legacy'"));
}

#[test]
fn a_rule_rejects_non_namespace_paths_and_non_rename_shapes() {
    use RenameRuleRefusal as R;
    let src = "namespace top { namespace a {} namespace b {} namespace A = a;\n\
               int value; inline namespace X { namespace conflict {} }\n\
               inline namespace Y { namespace conflict {} } }";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let plan =
                |from, to| rename_rule_plan(fe.ast, fe.sm, &syms(fe, from).0, &syms(fe, to).0);
            for (from, to, expected) in [
                ("top::a", "top::a", R::Identity),
                ("top::a", "top::acme::a", R::DepthChanges),
                ("top::a", "outer::acme", R::SeveralComponents),
                ("top::none", "top::acme", R::NotANamespace(1)),
                ("top::value", "top::acme", R::NotANamespace(1)),
                ("top::A", "top::acme", R::AliasComponent(1)),
                ("top::conflict", "top::acme", R::Ambiguous(1)),
                (
                    "top::X",
                    "top::acme",
                    R::Opening {
                        decl: namespace(fe, &["top", "X"]),
                        reason: RequalReason::UnsupportedForm,
                    },
                ),
                (
                    "top::a",
                    "top::b",
                    R::Opening {
                        decl: namespace(fe, &["top", "a"]),
                        reason: RequalReason::QualifierUnstable,
                    },
                ),
            ] {
                assert_eq!(plan(from, to), Err(expected), "{compat} {from} -> {to}");
            }
        });
    }
}

#[test]
fn proposed_prefixes_work_in_an_ordinary_session() {
    let src = "namespace one { int f() { return 7; } }\n\
               namespace wrong { int f() { return 3; } }\n\
               namespace via = one;\n\
               namespace via_macro = one;\n\
               #define via_macro wrong\n\
               using namespace one;\n\
               int qualify() { return one::f(); }\n\
               int insert() { return f(); }\n\
               int main() { return !(qualify() == 7 && insert() == 7); }\n";
    check(
        src,
        |fe| {
            Ok(RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE))
        },
        &[("one::f", Expr, 1, "via", "ok via"), ("return ^f();", Expr, 0, "via", "ok via")],
    );
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let row = row_at(fe, src, "one::f", Expr);
            let symbol = fe.ast.symbols().intern("via_macro");
            assert_eq!(
                respell_admissible_written(
                    &session,
                    row,
                    1,
                    NsRef::Real(namespace(fe, &["one"])),
                    &[symbol],
                    false,
                ),
                Err(R::QualifierIsMacro(symbol)),
            );
        });
    }
    oracle(&src.replace("one::f", "via::f").replace("return f();", "return via::f();"), None);
    oracle(
        &src.replace("one::f", "via_macro::f").replace("qualify() == 7", "qualify() == 3"),
        None,
    );
}

#[test]
fn each_macro_proposal_has_its_own_certificate() {
    let src = "#define CALL legacy::f()\n\
               namespace outer {\n\
               namespace legacy { int f() { return 7; } }\n\
               namespace wrong { int f() { return 0; } }\n\
               int use() { return CALL; } }\n\
               int main() { return outer::use() - 7; }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let offset = src.find("legacy::f").unwrap() + "legacy::".len();
            let (_, row) = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == Expr
                        && r.range.lo.is_macro()
                        && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo))
                            == Some((fe.main_file.unwrap(), offset as u32)))
                    .then_some((r, id))
                })
                .expect("macro-received call row");

            for good_first in [false, true] {
                let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
                let target = projected_respell_target(&session, row, 1).unwrap();
                let query = |spelling| {
                    let (path, rooted) = syms(fe, spelling);
                    respell_admissible_written(&session, row, 1, target, &path, rooted)
                };
                let choices = if good_first { ["acme", "wrong"] } else { ["wrong", "acme"] };
                for spelling in choices.into_iter().chain(choices) {
                    assert_eq!(query(spelling).is_ok(), spelling == "acme", "{compat} {spelling}");
                }
            }
        });
    }
    let edited = src.replace("namespace legacy", "namespace acme");
    oracle(&edited.replace("legacy::f", "acme::f"), None);
    oracle(
        &edited.replace("legacy::f", "wrong::f").replace("outer::use() - 7", "outer::use()"),
        None,
    );
}
