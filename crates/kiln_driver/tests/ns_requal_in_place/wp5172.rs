//! Ordinary tag hiding uses each declaration's namespace after a split.

use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NamespaceLookupAt, SplitSegment, SplitUsingDirective};
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, source: &str, text: &str) -> Loc {
    let offset = u32::try_from(source.find(text).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn reference_at(fe: &FrontEnd<'_, '_>, at: Loc, role: RefRole) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == role && row.range.lo == at).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} at {at:?}"))
}

fn assert_lookup(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    expr: WrittenRefId,
    elaborated: Option<WrittenRefId>,
    ambiguous: bool,
    destination: &[&str],
) {
    let global = NsRef::Real(fe.ast.tu);
    let as_written = respell_admissible(session, expr, 0, global, false);
    if ambiguous {
        assert_eq!(as_written, Err(RequalReason::QualifierUnstable));
    } else {
        assert_eq!(as_written, Ok(vec![]));
    }
    let expected: Vec<_> = destination.iter().map(|name| fe.ast.symbols().intern(name)).collect();
    assert_eq!(respell_admissible_projected(session, expr, 0, true), Ok(expected));
    if let Some(tag) = elaborated {
        assert_eq!(respell_admissible(session, tag, 0, global, false), Ok(vec![]));
    }
}

#[test]
fn whole_opening_splits_preserve_hiding_only_within_a_namespace() {
    for compat in ["19", "22"] {
        for (tag, ty, value, expr, inline) in [
            (
                "struct stat { int n; };",
                "struct",
                "constexpr int stat(int x) { return x + 17; }",
                "stat(0) - 17",
                false,
            ),
            ("enum stat { seed = 17 };", "enum", "constexpr int stat = 17;", "stat - 17", true),
            (
                "namespace types { using stat = int; }",
                "",
                "constexpr int stat = 17;",
                "stat - 17",
                false,
            ),
        ] {
            let wrap = |decl: &str| {
                if inline { format!("inline namespace v1 {{ {decl} }}") } else { decl.to_owned() }
            };
            let value_opening = format!("namespace legacy {{ {} }}", wrap(value));
            let anchor = "namespace legacy { int anchor; }";
            let tail = if ty.is_empty() {
                format!("int main() {{ return {expr}; }}\n")
            } else {
                format!("{ty} stat item;\nint main() {{ return {expr}; }}\n")
            };
            let source = format!(
                "namespace legacy {{ {} }}\n{value_opening}\n{anchor}\nusing namespace legacy;\n{tail}",
                wrap(tag),
            );
            let test = Sources::new("", &source);
            for move_value in [false, true] {
                let selected = if move_value { &value_opening } else { anchor };
                let mut path = vec![if move_value { "acme" } else { "legacy" }];
                if inline {
                    path.push("v1");
                }
                let alias = ty.is_empty();
                let ambiguous = move_value || alias;
                test.check(compat, |fe| {
                    let ast = fe.ast;
                    let moved_at = at(fe, &source, selected);
                    let moved =
                        ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
                    let acme = ast.symbols().intern("acme");
                    let new_path = [acme];
                    let alias_path =
                        [ast.symbols().intern("legacy"), ast.symbols().intern("types")];
                    let boundary = at(fe, &source, &tail);
                    let add = |path| AddedUsingDirective {
                        at: boundary,
                        written: path,
                        rooted: true,
                        target: path,
                        guard: false,
                        at_boundary: None,
                    };
                    let mut additions = vec![add(&new_path)];
                    if alias {
                        additions.push(add(&alias_path));
                    }
                    let pp = fe.pp.record().unwrap();
                    let openings = [moved];
                    let session = RequalSession::with_retained_openings(
                        ast, fe.sm, pp, &openings, acme, &additions,
                    )
                    .unwrap();
                    let expr = reference_at(fe, at(fe, &source, expr), RefRole::Expr);
                    let tag = (!alias)
                        .then(|| reference_at(fe, at(fe, &source, "stat item"), RefRole::Type));
                    assert_lookup(fe, &session, expr, tag, ambiguous, &path);
                });
                let directive = if alias {
                    "using namespace ::acme;\nusing namespace ::legacy::types;\n"
                } else {
                    "using namespace ::acme;\n"
                };
                let edited = source
                    .replacen(selected, &selected.replacen("legacy", "acme", 1), 1)
                    .replace(&tail, &format!("{directive}{tail}"));
                clang(&test, compat, &edited, ambiguous.then_some("ambiguous"));
                let qualified = edited.replace(expr, &format!("::{}::{expr}", path.join("::")));
                clang(&test, compat, &qualified, None);
            }
        }
    }
}

#[test]
fn segments_split_a_tag_from_the_function_in_the_same_opening() {
    let function = "constexpr int stat(int x) { return x + 17; }";
    let anchor = "int anchor;";
    let source = format!(
        "namespace legacy {{\nstruct stat {{ int n; }};\n{function}\n{anchor}\n}}\nusing namespace legacy;\nstruct stat item;\nint main() {{ return stat(0) - 17; }}\n",
    );
    for compat in ["19", "22"] {
        let test = Sources::new("", &source);
        for (cut_before, destination, ambiguous) in
            [(anchor, "legacy", false), (function, "acme", true)]
        {
            test.check(compat, |fe| {
                let ast = fe.ast;
                let opening = opening(fe, "main.cpp", "legacy");
                let cut = at(fe, &source, cut_before);
                let acme = ast.symbols().intern("acme");
                let segment = |start, end, side| OpeningWrapSegment { opening, start, end, side };
                let segments = [
                    segment(None, Some(cut), SplitSide::Retained),
                    segment(Some(cut), None, SplitSide::Moved),
                ];
                let added = AddedUsingDirective {
                    at: at(fe, &source, "struct stat item"),
                    written: &[acme],
                    rooted: true,
                    target: &[acme],
                    guard: false,
                    at_boundary: None,
                };
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    &segments,
                    acme,
                    &[added],
                )
                .unwrap();
                let expr = reference_at(fe, at(fe, &source, "stat(0)"), RefRole::Expr);
                let tag = reference_at(fe, at(fe, &source, "stat item"), RefRole::Type);
                assert_lookup(fe, &session, expr, Some(tag), ambiguous, &[destination]);
            });
            let edited = source
                .replace(cut_before, &format!("}}\nnamespace acme {{\n{cut_before}"))
                .replace("struct stat item;", "using namespace ::acme;\nstruct stat item;");
            clang(&test, compat, &edited, ambiguous.then_some("ambiguous"));
            let qualified = edited.replace("stat(0)", &format!("::{destination}::stat(0)"));
            clang(&test, compat, &qualified, None);
        }
    }
}

#[test]
fn ordinary_lookup_is_ambiguous_before_adl_after_a_split() {
    let source = "namespace legacy {\n\
        struct R { friend int f(R) { return 7; } };\n\
        struct f {};\n\
        int f(int) { return 3; }\n\
        }\n\
        using namespace legacy;\n\
        int u(legacy::R r) { return f(r); }\n\
        int main() { return u({}) != 7; }\n";
    let edited = source
        .replace("int f(int)", "}\nnamespace acme {\nint f(int)")
        .replace("int u(", "using namespace ::acme;\nint u(");
    let test = Sources::new("", source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let opening = opening(fe, "main.cpp", "legacy");
            let cut = at(fe, source, "int f(int)");
            let acme = ast.symbols().intern("acme");
            let segments = [
                SplitSegment { opening, start: None, end: Some(cut), side: SplitSide::Retained },
                SplitSegment { opening, start: Some(cut), end: None, side: SplitSide::Moved },
            ];
            let directive = SplitUsingDirective {
                at: at(fe, source, "int u("),
                opening: ast.tu,
                rooted: true,
                written: &[acme],
                target: &[acme],
                guard: kiln_ast::ns_lookup::SplitNamespaceGuard::None,
                at_boundary: None,
            };
            let projected =
                NamespaceLookupAt::with_split_segments(ast, fe.sm, &segments, acme, &[directive])
                    .unwrap();
            let call = at(fe, source, "f(r)");
            let id = reference_at(fe, call, RefRole::Expr);
            assert!(ast.written_refs.adl_set(id).is_some());
            let enclosing = ast.written_refs.get(id).enclosing.unwrap();
            let name = DeclName::ident(ast.symbols().intern("f"));
            let ordinary = projected
                .lookup(call, enclosing, &[], false, name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert!(matches!(ordinary.found, NsLookupResult::Ambiguous(_)), "{ordinary:?}");
        });
        clang(&test, compat, source, None);
        clang(&test, compat, &edited, Some("ambiguous"));
    }
}
