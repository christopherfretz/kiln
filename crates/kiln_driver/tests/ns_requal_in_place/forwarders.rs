//! Synthetic using-declaration overlay at each positional lookup entry point.

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{
    BoundarySide, Forwarded, PositionedLookup, SplitSegment, SplitSide, SplitUsingDirective,
    SyntheticUsing,
};
use kiln_pp::PpRecordScope;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

fn offset(src: &str, needle: &str) -> u32 {
    u32::try_from(src.find(needle).unwrap_or_else(|| panic!("missing {needle}"))).unwrap()
}

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), offset(src, needle))
}

fn ident(fe: &FrontEnd<'_, '_>, name: &str) -> DeclName {
    DeclName::ident(fe.ast.symbols().intern(name))
}

fn symbols<const N: usize>(fe: &FrontEnd<'_, '_>, parts: [&str; N]) -> [Symbol; N] {
    parts.map(|s| fe.ast.symbols().intern(s))
}

fn forwarder<'a>(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    spot: &str,
    scope: NsRef,
    qualifier: &'a [Symbol],
    name: DeclName,
) -> SyntheticUsing<'a> {
    SyntheticUsing {
        file: fe.main_file.unwrap(),
        offset: offset(src, spot),
        scope,
        qualifier,
        name,
    }
}

fn was_forwarded(result: &PositionedLookup, decl: DeclId, index: u32) {
    assert!(result.found.is_found(), "{result:?}");
    assert!(result.forwarded.contains(&Forwarded { decl, forwarder: index }), "{result:?}");
    assert!(result.found.entries().iter().any(|e| e.decl == decl && e.found == decl), "{result:?}");
}

#[test]
fn forwarder_ordinary_qualified_and_nominated_visibility() {
    let src = "
        constexpr int f(long) { return 1; }
        namespace dest { constexpr int f(int) { return 2; } }
        namespace elsewhere { constexpr int f(double) { return 3; } }
        namespace legacy {
          using namespace elsewhere;
          /*before*/
          /*insert*/
          /*after*/
          namespace nested { /*inside*/ }
        }
        namespace outside { using namespace legacy; /*nominated*/ }
    ";
    let oracle = src
        .replace("/*before*/", "static_assert(f(0.0) == 3);")
        .replace("/*insert*/", "using ::dest::f;")
        .replace("/*after*/", "static_assert(f(0) == 2 && legacy::f(0) == 2);")
        .replace("/*inside*/", "static_assert(f(0) == 2);")
        .replace("/*nominated*/", "static_assert(f(0) == 2);")
        + "int main() {}";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let nested = opening(fe, "main.cpp", "nested");
            let outside = opening(fe, "main.cpp", "outside");
            let path = symbols(fe, ["dest"]);
            let name = ident(fe, "f");
            let legacy_path = symbols(fe, ["legacy"]);
            let statement = forwarder(fe, src, "/*insert*/", NsRef::Real(legacy), &path, name);
            let before_count = (ast.decls.len(), ast.lookup.len(), ast.written_refs.len());
            let cf = NsCounterfactual { synthetic: &[statement], ..Default::default() };
            assert!(!cf.is_empty());
            let base = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let run = |view: &NamespaceLookupAt<'_, '_>, enclosure, pos, path: &[Symbol]| {
                view.lookup(
                    at(fe, src, pos),
                    enclosure,
                    path,
                    !path.is_empty(),
                    name,
                    LookupKind::Ordinary,
                )
                .unwrap()
                .unwrap()
            };
            let baseline = run(&base, legacy, "/*after*/", &[]);
            let view = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
            let [decl] = view.synthetic_brought(0) else { panic!("one brought function") };
            for (enclosing, pos, path) in [
                (legacy, "/*insert*/", [].as_slice()),
                (legacy, "/*after*/", &[]),
                (legacy, "/*after*/", legacy_path.as_slice()),
                (nested, "/*inside*/", &[]),
                (outside, "/*nominated*/", &[]),
            ] {
                was_forwarded(&run(&view, enclosing, pos, path), *decl, 0);
            }
            assert_eq!(
                run(&view, legacy, "/*before*/", &[]),
                run(&base, legacy, "/*before*/", &[]),
            );
            let early_qualified = run(&view, legacy, "/*before*/", &legacy_path);
            assert!(early_qualified.forwarded.is_empty());
            assert!(early_qualified.found.single().is_some());
            assert_eq!(run(&view, legacy, "/*after*/", &legacy_path).found.entries().len(), 1);
            was_forwarded(
                &view.lookup_at_end(NsRef::Real(legacy), name, LookupKind::Ordinary).unwrap(),
                *decl,
                0,
            );
            assert_eq!(run(&base, legacy, "/*after*/", &[]), baseline);
            assert_eq!(
                view.lookup_in_namespace(NsRef::Real(outside), name),
                Err(NsViewError::Forwarder(0)),
            );
            assert_eq!((ast.decls.len(), ast.lookup.len(), ast.written_refs.len()), before_count);
        });
        Sources::new("", &oracle).check(compat, |_| {});
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the split boundary and ADL checks share one native fixture"
)]
fn forwarder_split_boundary_template_and_adl() {
    let src = "
        namespace legacy {
          struct A {};
          template<class T> constexpr int before(T a) { return impl(a); }
          /*move*/
          template<class T> constexpr int impl(T) { return 6; }
          /*cut*/
          template<class T> constexpr int after(T a) { return impl<T>(a); }
          constexpr int plain() { return impl(0); }
          /*late*/
        }
    ";
    let oracle = src
        .replace("/*move*/", "} namespace dest {")
        .replace("/*cut*/", "} namespace legacy { using ::dest::impl;")
        + "static_assert(legacy::after(0) == 6 && legacy::before(legacy::A{}) == 6);\nint main() {}";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let dest_path = symbols(fe, ["dest"]);
            let name = ident(fe, "impl");
            let cut = at(fe, src, "/*cut*/");
            let moving = at(fe, src, "/*move*/");
            let segments = [
                SplitSegment {
                    opening: legacy,
                    start: None,
                    end: Some(moving),
                    side: SplitSide::Retained,
                },
                SplitSegment {
                    opening: legacy,
                    start: Some(moving),
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                SplitSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let split = || {
                NamespaceLookupAt::with_split_segments(ast, fe.sm, &segments, dest_path[0], &[])
                    .unwrap()
            };
            let stmt = forwarder(fe, src, "/*cut*/", NsRef::Real(legacy), &dest_path, name);
            let look = split().with_synthetic_usings(&[stmt]).unwrap();
            let [impl_decl] = look.synthetic_brought(0) else { panic!("one brought template") };
            let before = at(fe, src, "impl(a)");
            let after = at(fe, src, "impl<T>");
            for pos in [cut, after, at(fe, src, "impl(0)")] {
                let result = look
                    .lookup(pos, legacy, &[], false, name, LookupKind::Ordinary)
                    .unwrap()
                    .unwrap();
                was_forwarded(&result, *impl_decl, 0);
                assert_eq!(
                    ast.decls.get(result.found.single().unwrap()).kind(),
                    DeclKind::FunctionTemplate
                );
            }
            assert!(
                look.lookup(before, legacy, &[], false, name, LookupKind::Ordinary)
                    .unwrap()
                    .unwrap()
                    .found
                    .is_not_found()
            );
            assert!(
                look.adl_lookup(before, legacy, &[NsRef::Real(legacy)], &[], name)
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(
                look.adl_lookup(after, legacy, &[NsRef::Real(legacy)], &[], name).unwrap()[0].decl,
                *impl_decl
            );
            let adl = look.adl_candidates_at(after, legacy, &[NsRef::Real(legacy)], name).unwrap();
            was_forwarded(&adl[0], *impl_decl, 0);
            let legacy_path = symbols(fe, ["legacy"]);
            let at_ending_edge = look
                .lookup(cut, *impl_decl, &legacy_path, true, name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert!(at_ending_edge.found.is_not_found(), "{at_ending_edge:?}");
            let late = SyntheticUsing { offset: offset(src, "/*late*/"), ..stmt };
            let late = split().with_synthetic_usings(&[late]).unwrap();
            assert!(
                late.lookup(after, legacy, &[], false, name, LookupKind::Ordinary)
                    .unwrap()
                    .unwrap()
                    .found
                    .is_not_found()
            );
            was_forwarded(
                &late.lookup_at_end(NsRef::Real(legacy), name, LookupKind::Ordinary).unwrap(),
                *impl_decl,
                0,
            );
        });
        Sources::new("", &oracle).check(compat, |fe| {
            let decl_at = at(fe, &oracle, "impl(0)");
            let row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(_, row)| {
                    (row.range.lo == decl_at && row.role == RefRole::Expr).then_some(row)
                })
                .expect("written call through the real using-declaration");
            assert!(fe.ast.shadow_using(row.found.unwrap()).is_some());
            assert_eq!(
                fe.ast.enclosing_namespace_by_ctx(row.entity.unwrap()),
                opening(fe, "main.cpp", "dest")
            );
        });
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "the inline and rewrite checks share one native fixture")]
fn forwarder_inline_operator_literal_and_rewrite_lookup() {
    let src = "
        namespace legacy { struct A {}; struct B {}; }
        namespace dest {
          constexpr int operator+(legacy::A, int) { return 5; }
          constexpr int operator\"\"_k(unsigned long long d) { return int(d) + 2; }
          constexpr bool operator!=(legacy::A, legacy::B) { return false; }
        }
        namespace legacy {
          constexpr bool operator==(A, B) { return true; }
          /*before*/
          /*direct*/
          inline namespace version {
            /*inline-before*/
            /*insert*/
          }
          /*after*/
        }
        /*outside*/
    ";
    let oracle = src
        .replace("/*direct*/", "using ::dest::operator!=;")
        .replace("/*insert*/", "using ::dest::operator+; using ::dest::operator\"\"_k;")
        .replace("/*after*/", "static_assert(A{} + 0 == 5 && 4_k == 6 && operator+(A{}, 0) == 5);")
        .replace(
            "/*outside*/",
            "
            template<class X, class Y> concept Eq = requires(X x, Y y) { x == y; };
            static_assert(Eq<legacy::A, legacy::B> && !Eq<legacy::B, legacy::A>);
            static_assert(legacy::operator+(legacy::A{}, 0) == 5);
            static_assert(legacy::A{} + 0 == 5);
            int main() {}
        ",
        );
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let reopen = ast
                .namespace_defs()
                .filter(|d| ast.decls.get(d.decl).name() == ident(fe, "legacy"))
                .last()
                .unwrap()
                .decl;
            let legacy = NsRef::Real(ast.primary_context(reopen));
            let version = NsRef::Real(opening(fe, "main.cpp", "version"));
            let dest = symbols(fe, ["dest"]);
            let qualified = symbols(fe, ["legacy"]);
            let add = DeclName::operator(OverloadedOperator::Plus);
            let suffix = DeclName::literal_operator(ast.symbols().intern("_k"));
            let neq = DeclName::operator(OverloadedOperator::ExclaimEqual);
            let stmts = [
                forwarder(fe, src, "/*insert*/", version, &dest, add),
                forwarder(fe, src, "/*insert*/", version, &dest, suffix),
                forwarder(fe, src, "/*direct*/", legacy, &dest, neq),
            ];
            let view = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE)
                .unwrap()
                .with_synthetic_usings(&stmts)
                .unwrap();
            let before = at(fe, src, "/*before*/");
            let after = at(fe, src, "/*after*/");
            for (i, name) in [add, suffix].into_iter().enumerate() {
                let index = u32::try_from(i).unwrap();
                let decl = view.synthetic_brought(index)[0];
                assert!(
                    view.lookup_operator_unqualified(before, reopen, name)
                        .unwrap()
                        .found
                        .is_not_found()
                );
                was_forwarded(
                    &view.lookup_operator_unqualified(after, reopen, name).unwrap(),
                    decl,
                    index,
                );
                let result = view
                    .lookup(after, reopen, &qualified, true, name, LookupKind::Ordinary)
                    .unwrap()
                    .unwrap();
                was_forwarded(&result, decl, index);
                let inline_before = at(fe, src, "/*inline-before*/");
                assert!(
                    view.lookup_operator_unqualified(
                        inline_before,
                        opening(fe, "main.cpp", "version"),
                        name
                    )
                    .unwrap()
                    .found
                    .is_not_found()
                );
                assert!(
                    view.direct_namespace_lookup(after, reopen, legacy, name).unwrap().is_empty()
                );
                assert_eq!(
                    view.direct_namespace_lookup(after, reopen, version, name).unwrap()[0].decl,
                    decl
                );
            }
            assert!(view.adl_lookup(before, reopen, &[legacy], &[], add).unwrap().is_empty());
            assert_eq!(
                view.adl_lookup(after, reopen, &[legacy], &[], add).unwrap()[0].decl,
                view.synthetic_brought(0)[0]
            );
            assert!(view.direct_namespace_lookup(before, reopen, legacy, neq).unwrap().is_empty());
            assert_eq!(
                view.direct_namespace_lookup(after, reopen, legacy, neq).unwrap()[0].decl,
                view.synthetic_brought(2)[0]
            );
        });
        Sources::new("", &oracle).check(compat, |_| {});
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
fn forwarder_freezes_overloads_and_returns_visible_redeclaration() {
    let src = "
        namespace legacy {
          struct A { constexpr operator int() const { return 0; } };
        }
        namespace dest { constexpr int f(int); }
        namespace legacy { /*insert*/ }
        namespace dest {
          constexpr int f(int) { return 2; }
          constexpr int f(legacy::A) { return 3; }
        }
        /*after*/
    ";
    let oracle = src.replace("/*insert*/", "using ::dest::f;").replace(
        "/*after*/",
        "
          static_assert(f(legacy::A{}) == 2);
          static_assert(legacy::f(legacy::A{}) == 2);
          static_assert(dest::f(legacy::A{}) == 3);
          int main() {}
        ",
    );
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let dest = symbols(fe, ["dest"]);
            let name = ident(fe, "f");
            let stmt = forwarder(fe, src, "/*insert*/", legacy, &dest, name);
            let view = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE)
                .unwrap()
                .with_synthetic_usings(&[stmt])
                .unwrap();
            let [decl] = view.synthetic_brought(0) else { panic!("freeze one overload") };
            let [redecl, first] = ast.redecls_of(*decl).collect::<Vec<_>>()[..] else {
                panic!("one later redeclaration");
            };
            assert_eq!(*decl, first);
            let pos = at(fe, src, "/*after*/");
            let lookup = view.adl_lookup(pos, ast.tu, &[legacy], &[], name).unwrap();
            assert_eq!(lookup.len(), 1);
            assert_eq!(lookup[0].decl, redecl);
            let result = view.lookup_at_end(legacy, name, LookupKind::Ordinary).unwrap();
            was_forwarded(&result, redecl, 0);
            assert_eq!(result.found.single(), Some(redecl));
        });
        Sources::new("", &oracle).check(compat, |_| {});
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
fn forwarder_tag_hiding_and_direct_route_deduplication() {
    let src = "
        namespace dest { constexpr int f(int) { return 5; } constexpr int g(int) { return 6; } }
        namespace legacy { struct f {}; /*insert*/ }
        namespace both { using namespace dest; using namespace legacy; }
        /*after*/
    ";
    let oracle = src.replace("/*insert*/", "using ::dest::f; using ::dest::g;").replace(
        "/*after*/",
        "
            struct legacy::f tag;
            static_assert(legacy::f(0) == 5 && both::g(0) == 6);
            int main() {}
        ",
    );
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let both = NsRef::Real(opening(fe, "main.cpp", "both"));
            let dest = symbols(fe, ["dest"]);
            let (f, g) = (ident(fe, "f"), ident(fe, "g"));
            let first = forwarder(fe, src, "/*insert*/", legacy, &dest, f);
            let stmt = [first, SyntheticUsing { name: g, ..first }, first];
            let view = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE)
                .unwrap()
                .with_synthetic_usings(&stmt)
                .unwrap();
            let decl = view.synthetic_brought(0)[0];
            let lookup = view.lookup_at_end(legacy, f, LookupKind::Ordinary).unwrap();
            was_forwarded(&lookup, decl, 0);
            assert_eq!(lookup.found.single(), Some(decl));
            let tag = view.lookup_at_end(legacy, f, LookupKind::Tag).unwrap();
            assert!(tag.forwarded.is_empty());
            assert_eq!(ast.decls.get(tag.found.single().unwrap()).kind(), DeclKind::CXXRecord);
            for kind in [LookupKind::Type, LookupKind::Nested, LookupKind::Namespace] {
                assert!(view.lookup_at_end(legacy, f, kind).unwrap().forwarded.is_empty());
            }
            let all = view.lookup_at_end(legacy, f, LookupKind::All).unwrap();
            was_forwarded(&all, decl, 0);
            assert_eq!(all.found.entries().len(), 2);
            let single = view.lookup_at_end(both, g, LookupKind::Ordinary).unwrap();
            assert_eq!(single.found.single(), Some(view.synthetic_brought(1)[0]));
            assert!(single.forwarded.is_empty());
            assert_eq!(
                view.lookup_at_end(both, f, LookupKind::Ordinary),
                Err(NsViewError::Forwarder(0))
            );
        });
        Sources::new("", &oracle).check(compat, |_| {});
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
fn forwarder_cut_orders_ending_segment_directives_and_statements() {
    let src = "
        namespace origin { constexpr int f() { return 9; } }
        namespace legacy {
          int ending;
          /*cut*/
          int starting;
        }
    ";
    let oracle = src.replace(
        "/*cut*/",
        "
        using namespace ::origin;
        using ::origin::f;
        }
        namespace dest {
        using ::legacy::f;
        static_assert(f() == 9);
    ",
    ) + "int main() {}";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let end = ast.lookup_local(legacy, ident(fe, "ending")).single().unwrap();
            let origin = symbols(fe, ["origin"]);
            let legacy_path = symbols(fe, ["legacy"]);
            let dest = symbols(fe, ["dest"])[0];
            let name = ident(fe, "f");
            let cut = at(fe, src, "int starting");
            let segments = [
                SplitSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                SplitSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let directive = SplitUsingDirective {
                at: cut,
                opening: legacy,
                written: &origin,
                rooted: true,
                target: &origin,
                at_boundary: Some(BoundarySide::EndsSegment),
            };
            let end_stmt = forwarder(fe, src, "int starting", NsRef::Real(legacy), &origin, name);
            let start_stmt = forwarder(fe, src, "int starting", NsRef::New(0), &legacy_path, name);
            let base = || {
                NamespaceLookupAt::with_split_segments(ast, fe.sm, &segments, dest, &[directive])
                    .unwrap()
            };
            let by_directive = base().with_synthetic_usings(&[start_stmt]).unwrap();
            let d = by_directive.synthetic_brought(0)[0];
            let view = base().with_synthetic_usings(&[end_stmt, start_stmt]).unwrap();
            assert_eq!(view.synthetic_brought(0), [d]);
            assert_eq!(view.synthetic_brought(1), [d]);
            let in_ending =
                view.lookup(cut, end, &[], false, name, LookupKind::Ordinary).unwrap().unwrap();
            was_forwarded(&in_ending, d, 0);
            let in_starting =
                view.lookup(cut, legacy, &[], false, name, LookupKind::Ordinary).unwrap().unwrap();
            was_forwarded(&in_starting, d, 1);
        });
        Sources::new("", &oracle).check(compat, |_| {});
        clang(&sources, compat, &oracle, None);
    }
}

#[test]
fn unrelated_forwarder_preserves_lookup_across_a_starting_directive() {
    let src = "
        namespace origin { constexpr int g() { return 9; } }
        namespace other { int k(int); }
        namespace legacy {
          int ending;
          int moved;
          int starting;
          /*insert*/
        }
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let moved = ast.lookup_local(legacy, ident(fe, "moved")).single().unwrap();
            let starting = ast.lookup_local(legacy, ident(fe, "starting")).single().unwrap();
            let start = at(fe, src, "int moved");
            let cut = at(fe, src, "int starting");
            let segments = [
                SplitSegment {
                    opening: legacy,
                    start: None,
                    end: Some(start),
                    side: SplitSide::Retained,
                },
                SplitSegment {
                    opening: legacy,
                    start: Some(start),
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                SplitSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let origin = symbols(fe, ["origin"]);
            let directives = [SplitUsingDirective {
                at: cut,
                opening: legacy,
                written: &origin,
                rooted: true,
                target: &origin,
                at_boundary: Some(BoundarySide::StartsSegment),
            }];
            let dest = symbols(fe, ["dest"])[0];
            let other = symbols(fe, ["other"]);
            let statement =
                forwarder(fe, src, "/*insert*/", NsRef::Real(legacy), &other, ident(fe, "k"));
            let base = || {
                NamespaceLookupAt::with_split_segments(ast, fe.sm, &segments, dest, &directives)
                    .unwrap()
            };
            let without_overlay = base();
            let overlay = base().with_synthetic_usings(&[statement]).unwrap();
            let path = symbols(fe, ["legacy"]);
            let name = ident(fe, "g");
            let origin = opening(fe, "main.cpp", "origin");
            let original = ast.lookup_local(origin, name).single().unwrap();
            for kind in [LookupKind::Ordinary, LookupKind::All] {
                for (enclosing, expected) in [(moved, None), (starting, Some(original))] {
                    let baseline = without_overlay
                        .lookup(cut, enclosing, &path, true, name, kind)
                        .unwrap()
                        .unwrap();
                    let edited =
                        overlay.lookup(cut, enclosing, &path, true, name, kind).unwrap().unwrap();
                    assert_eq!(baseline.found.single(), expected, "{kind:?} at {enclosing:?}");
                    assert_eq!(edited, baseline);
                }
            }
        });
    }
}

#[test]
fn forwarder_moves_the_exact_edit_front_even_in_a_warmed_view() {
    let src = "
        namespace dest { int f(int); }
        namespace legacy {
          int before;
          /*insert*/
          int after;
        }
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let before = ast.lookup_local(legacy, ident(fe, "before")).single().unwrap();
            let after = ast.lookup_local(legacy, ident(fe, "after")).single().unwrap();
            let front = at(fe, src, "/*insert*/");
            let after_loc = at(fe, src, "int after");
            let dest = symbols(fe, ["dest"]);
            let stmt = forwarder(fe, src, "/*insert*/", NsRef::Real(legacy), &dest, ident(fe, "f"));
            let base = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            assert!(base.before_edit_front(after));
            assert!(!base.ends_before_edit_front(front));
            let view = base.with_synthetic_usings(&[stmt]).unwrap();
            assert!(view.before_edit_front(before));
            assert!(!view.before_edit_front(after));
            assert!(view.ends_before_edit_front(front));
            assert!(!view.ends_before_edit_front(after_loc));
        });
    }
}

#[test]
fn forwarder_refuses_decl_order_after_a_warmed_real_using_query() {
    let src = "
        namespace dest { int f(int); }
        namespace legacy { int f(char); /*insert*/ }
        namespace user { using legacy::f; /*use*/ }
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let user = NsRef::Real(opening(fe, "main.cpp", "user"));
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let dest = symbols(fe, ["dest"]);
            let f = ident(fe, "f");
            let stmt = forwarder(fe, src, "/*insert*/", legacy, &dest, f);
            let base = || NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let eager = base();
            let original = eager.lookup_at_end(user, f, LookupKind::Ordinary).unwrap();
            assert!(original.found.single().is_some());
            let view = eager.with_synthetic_usings(&[stmt]).unwrap();
            assert_eq!(
                view.lookup_at_end(user, f, LookupKind::Ordinary),
                Err(NsViewError::Forwarder(0))
            );
            assert_eq!(base().lookup_at_end(user, f, LookupKind::Ordinary), Ok(original));
        });
    }
}

#[test]
fn forwarder_checks_only_resolved_placement_and_function_sets() {
    let src = "
        namespace legacy { /*too early*/ }
        namespace dest {
          int f(int);
          int value;
          struct C {};
          template<class T> struct Box {};
        }
        namespace alias = dest;
        struct also_not_a_namespace {};
        namespace legacy { /*insert*/ }
        /*outside*/
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let base = || NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let dest = symbols(fe, ["dest"]);
            let alias = symbols(fe, ["alias"]);
            let class = symbols(fe, ["also_not_a_namespace"]);
            let unknown = symbols(fe, ["unknown"]);
            let valid = forwarder(fe, src, "/*insert*/", legacy, &dest, ident(fe, "f"));
            assert!(base().with_synthetic_usings(&[valid]).is_ok());
            let bad = [
                SyntheticUsing { offset: offset(src, "/*too early*/"), ..valid },
                SyntheticUsing { offset: offset(src, "/*outside*/"), ..valid },
                SyntheticUsing { offset: u32::MAX, ..valid },
                SyntheticUsing { qualifier: &[], ..valid },
                SyntheticUsing { qualifier: &alias, ..valid },
                SyntheticUsing { qualifier: &class, ..valid },
                SyntheticUsing { qualifier: &unknown, ..valid },
                SyntheticUsing { scope: NsRef::New(1), ..valid },
                SyntheticUsing { name: DeclName::EMPTY, ..valid },
                SyntheticUsing { name: ident(fe, "unknown"), ..valid },
                SyntheticUsing { name: ident(fe, "value"), ..valid },
                SyntheticUsing { name: ident(fe, "C"), ..valid },
                SyntheticUsing { name: ident(fe, "Box"), ..valid },
            ];
            for invalid in bad {
                assert!(
                    matches!(
                        base().with_synthetic_usings(&[valid, invalid]),
                        Err(NsViewError::InvalidSynthetic(1)),
                    ),
                    "{invalid:?}"
                );
            }
        });
    }
}

#[test]
fn forwarder_requires_known_placement_of_a_moved_function() {
    let src = "
        namespace dest { /*paste*/ }
        namespace legacy {
          int f(int);
          /*insert*/
        }
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let dest = opening(fe, "main.cpp", "dest");
            let f = ident(fe, "f");
            let decl = ast.lookup_local(legacy, f).single().unwrap();
            let dest_path = symbols(fe, ["dest"]);
            let stmt = forwarder(fe, src, "/*insert*/", NsRef::Real(legacy), &dest_path, f);
            let cf = NsCounterfactual {
                add: &[(NsRef::Real(dest), decl)],
                remove: &[(NsRef::Real(legacy), decl)],
                synthetic: &[stmt],
                ..Default::default()
            };
            assert!(matches!(
                NamespaceLookupAt::new(ast, fe.sm, &cf),
                Err(NsViewError::InvalidSynthetic(0))
            ));
            let placed = NamespaceLookupAt::with_placements(
                ast,
                fe.sm,
                &cf,
                &[(decl, at(fe, src, "/*paste*/"))],
            )
            .unwrap();
            assert_eq!(placed.synthetic_brought(0), [decl]);
            let pp = fe.pp.record().unwrap();
            let unplaced = RequalSession::new(ast, fe.sm, pp, &cf);
            assert_eq!(unplaced.projected_owner(decl), Err(RequalReason::Forwarder));
            let positions = [(decl, at(fe, src, "/*paste*/"))];
            let placed = RequalSession::with_placements(ast, fe.sm, pp, &cf, &positions).unwrap();
            assert_eq!(placed.forwarders()[0].preview.brought, [(decl, Vec::new())]);
        });
    }
}

#[test]
fn forwarder_header_location_must_have_one_entry() {
    let header = "namespace legacy { /*insert*/ }\n";
    let source = "namespace dest { int f(); }\n#include \"lookup.h\"\n";
    for compat in ["19", "22"] {
        for repeated in [false, true] {
            let src = if repeated {
                format!("{source}#include \"lookup.h\"\n")
            } else {
                source.to_owned()
            };
            Sources::new(header, &src).check(compat, |fe| {
                let legacy = opening(fe, "lookup.h", "legacy");
                let def = fe.ast.namespace_def(legacy).unwrap();
                let (file, _) = fe.sm.offset_of(def.namespace_kw).unwrap();
                let qualifier = symbols(fe, ["dest"]);
                let stmt = SyntheticUsing {
                    file,
                    offset: offset(header, "/*insert*/"),
                    scope: NsRef::Real(legacy),
                    qualifier: &qualifier,
                    name: ident(fe, "f"),
                };
                let view = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
                let installed = view.with_synthetic_usings(&[stmt]);
                if repeated {
                    assert!(
                        matches!(installed, Err(NsViewError::InvalidSynthetic(0))),
                        "{installed:?}"
                    );
                } else {
                    assert_eq!(installed.unwrap().synthetic_brought(0).len(), 1);
                }
            });
        }
    }
}

#[test]
fn forwarder_overlay_requires_driver_admission_for_requal() {
    let src = "
        namespace dest { constexpr int f() { return 7; } }
        namespace legacy { /*insert*/ constexpr int check() { return dest::f(); } }
    ";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let pos = at(fe, src, "f();");
            let row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, row)| {
                    (row.role == RefRole::Expr && row.range.lo == pos).then_some(id)
                })
                .unwrap();
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let dest = symbols(fe, ["dest"]);
            let stmt = forwarder(fe, src, "/*insert*/", legacy, &dest, ident(fe, "f"));
            let cf = NsCounterfactual { synthetic: &[stmt], ..Default::default() };
            let pp = fe.pp.record().unwrap();
            let check = |cf| {
                let session = RequalSession::new(fe.ast, fe.sm, pp, cf);
                kiln_driver::respell_admissible(&session, row, 0, NsRef::Real(fe.ast.tu), false)
            };
            assert_eq!(check(&NsCounterfactual::NONE), Ok(Vec::new()));
            assert_eq!(check(&cf), Err(RequalReason::Forwarder));
            let session = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
            assert!(matches!(
                kiln_driver::forwarder_admissible(&session, &stmt),
                Err(kiln_driver::ForwarderReason::NonRestoring { .. })
            ));
        });
    }
}

fn driver_split<'a>(
    fe: &FrontEnd<'a, '_>,
    src: &str,
    cut: &str,
    first: SplitSide,
) -> RequalSession<'a, 'static> {
    let open = opening(fe, "main.cpp", "legacy");
    let cut = at(fe, src, cut);
    let segments = [
        kiln_driver::OpeningWrapSegment { opening: open, start: None, end: Some(cut), side: first },
        kiln_driver::OpeningWrapSegment {
            opening: open,
            start: Some(cut),
            end: None,
            side: first.opposite(),
        },
    ];
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[open],
        &segments,
        symbols(fe, ["dest"])[0],
        &[],
    )
    .unwrap()
}

fn expression_at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, role: RefRole) -> WrittenRefId {
    let at = at(fe, src, needle);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == role && row.range.lo == at).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} at {needle}"))
}

#[test]
fn driver_forwarder_restores_calls_in_both_split_directions() {
    use kiln_driver::{ForwarderReason as R, forwarder_admissible, respell_admissible};
    let src = "namespace legacy {
  constexpr int impl(int) { return 6; }
  /*cut*/
  constexpr int plain() { return impl(0); }
  constexpr int qualified() { return legacy::impl(1); }
}
";
    for compat in ["19", "22"] {
        for first in [SplitSide::Moved, SplitSide::Retained] {
            Sources::new("", src).check(compat, |fe| {
                let legacy = opening(fe, "main.cpp", "legacy");
                let (scope, qualifier) = if first == SplitSide::Moved {
                    (NsRef::Real(legacy), "dest")
                } else {
                    (NsRef::New(0), "legacy")
                };
                let path = symbols(fe, [qualifier]);
                let name = ident(fe, "impl");
                let proposed = forwarder(fe, src, "/*cut*/", scope, &path, name);
                let base = || driver_split(fe, src, "/*cut*/", first);
                assert_eq!(
                    forwarder_admissible(&base(), &SyntheticUsing { qualifier: &[], ..proposed }),
                    Err(R::Unproved(kiln_driver::ForwarderUnproved::NameForm)),
                );
                let row = expression_at(fe, src, "impl(0)", RefRole::Expr);
                let as_written = |session: &RequalSession<'_, '_>| {
                    respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false)
                };
                assert!(as_written(&base()).is_err());
                let preview = forwarder_admissible(&base(), &proposed).unwrap();
                let [(decl, chain)] = preview.brought.as_slice() else { panic!("{preview:?}") };
                assert!(chain.is_empty());
                assert_eq!(fe.ast.decls.get(*decl).name(), name);
                let counts = (fe.ast.decls.len(), fe.ast.lookup.len(), fe.ast.written_refs.len());
                let installed = base().with_forwarders(&[proposed, proposed]).unwrap();
                assert_eq!(installed.forwarders().len(), 2);
                assert_eq!(installed.forwarders()[0].preview, preview);
                assert_eq!(as_written(&installed), Ok(Vec::new()));
                if first == SplitSide::Moved {
                    let second_use = expression_at(fe, src, "impl(1)", RefRole::Expr);
                    assert_eq!(
                        respell_admissible(
                            &installed,
                            second_use,
                            0,
                            NsRef::Real(fe.ast.tu),
                            false
                        ),
                        Ok(Vec::new()),
                    );
                }
                assert!(as_written(&base()).is_err());
                assert_eq!(
                    counts,
                    (fe.ast.decls.len(), fe.ast.lookup.len(), fe.ast.written_refs.len())
                );
            });
        }
    }
}

/// WP-5560: `^^` does not see through a using-declaration ([expr.reflect]/5),
/// so the one a split leaves behind keeps `&legacy::f` and breaks
/// `^^legacy::f`. No forwarder is admitted in a unit with reflection, which
/// is why the operand's query has no rule for one.
#[test]
fn driver_forwarder_is_not_admitted_beside_reflection_operands() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U};
    let src = "namespace legacy {
  int f(int);
  /*cut*/
  int g();
}
int (*c)(int) = &legacy::f;
";
    let operand = "constexpr auto r = ^^legacy::f;\n";
    for compat in ["19", "22"] {
        for (args, admitted) in [
            (&["-std=c++26", "-fno-reflection"][..], true),
            (&["-std=c++26", "-freflection"][..], false),
        ] {
            Sources::new("", src).check_with_args(compat, args, |fe| {
                let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
                let path = symbols(fe, ["dest"]);
                let statement = forwarder(fe, src, "/*cut*/", legacy, &path, ident(fe, "f"));
                let session = driver_split(fe, src, "/*cut*/", SplitSide::Moved);
                match session.with_forwarders(&[statement]) {
                    Ok(_) => assert!(admitted),
                    Err(refusal) => {
                        assert!(!admitted, "{refusal:?}");
                        assert_eq!(refusal.reason, R::Unproved(U::Observer));
                    }
                }
            });
        }
        // What the edit does to each.
        let edited = src
            .replace("legacy {\n", "dest {\n")
            .replace("/*cut*/", "}\nnamespace legacy {\n  using ::dest::f;");
        for (tail, errors) in [("", false), (operand, true)] {
            let sources = Sources::new("", &format!("{edited}{tail}"));
            let args = [
                "-std=c++26".to_owned(),
                "-freflection".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                sources.0.join("main.cpp").display().to_string(),
            ];
            let report =
                run_front_end("kiln++", &args, FrontEndOptions::default(), |_| ()).unwrap();
            assert_eq!(report.errors > 0, errors, "{edited}{tail}");
        }
    }
}

#[test]
fn driver_forwarder_refusal_checks_are_ordered() {
    use kiln_driver::forwarder_admissible;
    use kiln_driver::{ForwarderPlacement as P, ForwarderReason as R, ForwarderUnproved as U};
    let src = "namespace legacy {
  constexpr int f(int n) { return n; }
  constexpr int f(char n) { return n; }
  int value;
  struct Type {};
  template<class> struct ClassTemplate {};
  /*cut*/
  constexpr int f(char);
  int test() { return f(1); }
  struct Body { int member; };
  extern \"C\" { int linked(); }
  /*right*/
  #define dest hidden
  /*macro*/
}
namespace alias = legacy;
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = driver_split(fe, src, "/*cut*/", SplitSide::Moved);
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let path = symbols(fe, ["dest"]);
            let f = ident(fe, "f");
            let stmt = |spot, scope, name| forwarder(fe, src, spot, scope, &path, name);
            let verdict =
                |spot, scope, name| forwarder_admissible(&session, &stmt(spot, scope, name));
            for bad in ["return f(1)", "int member", "int linked"] {
                assert!(
                    matches!(verdict(bad, legacy, f), Err(R::Placement(P::Boundary(_)))),
                    "{bad}"
                );
            }
            assert_eq!(verdict("/*right*/", NsRef::New(0), f), Err(R::Placement(P::ScopeMismatch)));
            assert_eq!(verdict("/*macro*/", legacy, f), Err(R::MacroSpelling(path[0])));
            assert_eq!(verdict("/*right*/", legacy, ident(fe, "missing")), Err(R::NamesNothing));
            for kind in ["value", "Type", "ClassTemplate"] {
                let name = ident(fe, kind);
                let Err(R::NotFunction { decl }) = verdict("/*cut*/", legacy, name) else {
                    panic!("{kind}: {:?}", verdict("/*cut*/", legacy, name));
                };
                assert_eq!(fe.ast.decls.get(decl).name(), name);
            }
            let Err(R::Conflict { with }) = verdict("/*cut*/", legacy, f) else {
                panic!("expected retained redeclaration: {:?}", verdict("/*cut*/", legacy, f));
            };
            assert_eq!(fe.ast.decls.get(with).loc(), at(fe, src, "f(char);"));
            let alias = symbols(fe, ["alias"]);
            assert_eq!(
                forwarder_admissible(
                    &session,
                    &SyntheticUsing { qualifier: &alias, ..stmt("/*right*/", legacy, f) }
                ),
                Err(R::NamesNothing),
            );
            let recursive = symbols(fe, ["legacy"]);
            let own = forwarder(fe, src, "/*right*/", legacy, &recursive, ident(fe, "test"));
            assert!(matches!(
                forwarder_admissible(&session, &own),
                Err(R::Unproved(U::OwnMember { .. }))
            ));
        });
    }
}

#[test]
fn driver_forwarder_restores_operators_literal_suffixes_and_template_ids() {
    use kiln_driver::respell_admissible;
    let src = "struct A {};
namespace legacy {
  constexpr int operator+(A, int) { return 3; }
  constexpr int operator\"\"_k(unsigned long long) { return 4; }
  template<class T> constexpr int impl(T) { return 5; }
  /*cut*/
  static_assert(A{} + 0 == 3);
  static_assert(4_k == 4);
  static_assert(impl<char>('a') == 5);
}
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let base = || driver_split(fe, src, "/*cut*/", SplitSide::Moved);
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let path = symbols(fe, ["dest"]);
            let names = [
                DeclName::operator(OverloadedOperator::Plus),
                DeclName::literal_operator(symbols(fe, ["_k"])[0]),
                ident(fe, "impl"),
            ];
            let proposed = names.map(|name| forwarder(fe, src, "/*cut*/", legacy, &path, name));
            let installed = base().with_forwarders(&proposed).unwrap();
            for (needle, role) in [
                ("+ 0", RefRole::Operator),
                ("_k == 4", RefRole::UdSuffix),
                ("impl<char>", RefRole::Expr),
            ] {
                let row = expression_at(fe, src, needle, role);
                assert!(
                    respell_admissible(&base(), row, 0, NsRef::Real(fe.ast.tu), false).is_err(),
                    "{needle}"
                );
                assert_eq!(
                    respell_admissible(&installed, row, 0, NsRef::Real(fe.ast.tu), false),
                    Ok(Vec::new()),
                    "{needle}",
                );
            }
        });
        let edited = src.replace(
            "/*cut*/", "} namespace legacy { using ::dest::operator+; using ::dest::operator\"\"_k; using ::dest::impl;",
        ).replace("namespace legacy {", "namespace dest {").replacen(
            "} namespace dest { using", "} namespace legacy { using", 1,
        );
        Sources::new("", &edited).check(compat, |_| {});
    }
}

#[test]
fn driver_forwarder_distinguishes_written_and_inherited_later_defaults() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    for (first, last, refused) in [
        ("int f(int);", "int f(int n = 7) { return n; }", true),
        ("int f(int = 7);", "int f(int n) { return n; }", false),
        ("template<class T> int f();", "template<class T = int> int f() { return 7; }", true),
        ("template<class T = int> int f();", "template<class T> int f() { return 7; }", false),
    ] {
        let source = format!(
            "namespace legacy {{ {first} }}\nnamespace legacy {{ /*paste*/ }}\nnamespace legacy {{ {last} }}"
        );
        for compat in ["19", "22"] {
            Sources::new("", &source).check(compat, |fe| {
                let legacy = opening(fe, "main.cpp", "legacy");
                let opens: Vec<_> = fe.ast.namespace_defs().map(|def| def.decl).collect();
                let path = symbols(fe, ["dest"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opens[0], opens[2]],
                    path[0],
                    &[],
                )
                .unwrap();
                let spec =
                    forwarder(fe, &source, "/*paste*/", NsRef::Real(legacy), &path, ident(fe, "f"));
                let preview = forwarder_admissible(&session, &spec);
                if refused {
                    let Err(R::Unproved(U::LaterDefault { decl })) = preview else {
                        panic!("{compat}: {preview:?}\n{source}");
                    };
                    assert_eq!(fe.ast.decls.lexical_ctx(decl), Some(opens[2]));
                } else {
                    assert!(preview.is_ok(), "{compat}: {preview:?}\n{source}");
                }
            });
        }
    }
}

#[test]
fn driver_forwarder_reports_retained_participants_from_every_opening() {
    use kiln_driver::{ForwarderReason as R, forwarder_admissible};
    for (first, retained, refused) in [
        ("int f(int);", "int f(int);", "f(int);"),
        ("int f(int);", "struct S { friend int f(int); };", "f(int);"),
        ("int f(int);", "int g() { int f(int); return f(0); }", "f(int);"),
        ("template<class T> int f(T);", "template<class T> int f(T);", "f(T);"),
        ("template<class T> int f(T);", "template<> int f<char>(char);", "f<char>(char);"),
    ] {
        for keep in [false, true] {
            let retained = if keep { retained } else { "" };
            let source = format!(
                "namespace legacy {{ {first} }}\nnamespace legacy {{ /*paste*/ {retained} }}"
            );
            for compat in ["19", "22"] {
                Sources::new("", &source).check(compat, |fe| {
                    let legacy = opening(fe, "main.cpp", "legacy");
                    let path = symbols(fe, ["dest"]);
                    let base = RequalSession::with_retained_openings(
                        fe.ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &[legacy],
                        path[0],
                        &[],
                    )
                    .unwrap();
                    let spec = forwarder(
                        fe,
                        &source,
                        "/*paste*/",
                        NsRef::Real(legacy),
                        &path,
                        ident(fe, "f"),
                    );
                    let verdict = forwarder_admissible(&base, &spec);
                    if keep {
                        let Err(R::Conflict { with }) = verdict else {
                            panic!("{verdict:?}\n{source}")
                        };
                        let at = u32::try_from(source.rfind(refused).unwrap()).unwrap();
                        assert_eq!(
                            fe.sm.offset_of(fe.ast.decls.get(with).loc()),
                            Some((fe.main_file.unwrap(), at)),
                            "{source}",
                        );
                    } else {
                        assert!(verdict.is_ok(), "{verdict:?}\n{source}");
                    }
                });
            }
        }
    }
}

fn driver_split_forwarder(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    name: &str,
) -> Result<kiln_driver::ForwarderPreview, kiln_driver::ForwarderReason> {
    let legacy = opening(fe, "main.cpp", "legacy");
    let path = symbols(fe, ["dest"]);
    let base = RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[legacy],
        path[0],
        &[],
    )
    .unwrap();
    let proposed = forwarder(fe, source, "/*paste*/", NsRef::Real(legacy), &path, ident(fe, name));
    let preview = kiln_driver::forwarder_admissible(&base, &proposed);
    if let Err(reason) = &preview {
        let refusal = base.with_forwarders(&[proposed]).unwrap_err();
        assert_eq!(&refusal.reason, reason);
    }
    preview
}

fn replay_split_forwarder(
    sources: &Sources,
    compat: &str,
    source: &str,
    name: &str,
    error: Option<&str>,
) {
    clang(sources, compat, &split_forwarder_edit(source, name), error);
}

fn split_forwarder_edit(source: &str, name: &str) -> String {
    source
        .replacen("namespace legacy", "namespace dest", 1)
        .replace("/*paste*/", &format!("using ::dest::{name};"))
        + "\nint main() {}"
}

#[test]
fn driver_forwarder_reports_the_written_retained_friend() {
    use kiln_driver::ForwarderReason::Conflict;
    const FRIEND_ERROR: &str = "cannot befriend target of using declaration";
    const SPECIALIZATION_ERROR: &str =
        "no function template matches function template specialization";
    let first = "int f(int) { return 1; }";
    let primary = "template<class T> int t(T) { return 1; }";
    for (moved, retained, tail, name, written, error) in [
        (
            first,
            "template<class T> struct C { friend int f(int); };",
            "",
            "f",
            "f(int);",
            FRIEND_ERROR,
        ),
        (
            "int f(int);",
            "template<class T> struct C { friend int f(int) { return 2; } };",
            "",
            "f",
            "f(int) {",
            FRIEND_ERROR,
        ),
        (first, "struct C { friend int f(int); };", "", "f", "f(int);", FRIEND_ERROR),
        (
            "int f(int);",
            "struct C { friend int f(int) { return 2; } };",
            "",
            "f",
            "f(int) {",
            FRIEND_ERROR,
        ),
        (primary, "struct C { friend int t<>(int); };", "", "t", "t<>(int);", SPECIALIZATION_ERROR),
        (
            primary,
            "struct C { friend int t<int>(int); };",
            "",
            "t",
            "t<int>(int);",
            SPECIALIZATION_ERROR,
        ),
        (
            primary,
            "template<class T> struct C { friend int t<>(T); };",
            "",
            "t",
            "t<>(T);",
            "no candidate function template was found for dependent friend function template specialization",
        ),
        (
            first,
            "template<class T> struct C;",
            "template<class T> struct legacy::C { friend int f(int); };",
            "f",
            "f(int);",
            FRIEND_ERROR,
        ),
        (
            first,
            "template<class T> struct C { struct Inner; };",
            "template<class T> struct legacy::C<T>::Inner { friend int f(int); };",
            "f",
            "f(int);",
            FRIEND_ERROR,
        ),
    ] {
        let source = format!(
            "namespace legacy {{ {moved} }}\nnamespace legacy {{ /*paste*/ {retained} }}\n{tail}"
        );
        for compat in ["19", "22"] {
            let sources = Sources::new("", &source);
            sources.check(compat, |fe| {
                let preview = driver_split_forwarder(fe, &source, name);
                let Err(Conflict { with }) = preview else { panic!("{preview:?}\n{source}") };
                assert_eq!(fe.ast.decls.get(with).kind(), DeclKind::Friend);
                assert_eq!(fe.ast.decls.get(with).loc(), at(fe, &source, written));
            });
            replay_split_forwarder(&sources, compat, &source, name, Some(error));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FriendFamilyUse {
    NeverNamed,
    OnlyNamed,
    GccInstantiates,
    AllInstantiate,
}

fn check_pattern_friend_native_edit(
    sources: &Sources,
    edited: &str,
    clang_rejects: bool,
    gcc_rejects: bool,
) {
    let path = sources.0.join("edited.cpp");
    std::fs::write(&path, edited).unwrap();
    let clang_error = clang_rejects.then_some("cannot befriend target of using declaration");
    let gcc_error = gcc_rejects.then_some("conflicts with a previous declaration");
    for (compiler, error) in
        [("clang++-19", clang_error), ("clang++-22", clang_error), ("g++-14", gcc_error)]
    {
        let output = match Command::new(compiler)
            .env("LC_ALL", "C")
            .args(["-std=c++20", "-fsyntax-only"])
            .arg(&path)
            .output()
        {
            Ok(output) => output,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping oracle {compiler}: {err}");
                continue;
            }
            Err(err) => panic!("could not run {compiler}: {err}"),
        };
        let diagnostics = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), error.is_none(), "{compiler}: {diagnostics}\n{edited}");
        if let Some(error) = error {
            assert!(diagnostics.contains(error), "{compiler}: {diagnostics}\n{edited}");
        }
    }
}

#[test]
fn driver_forwarder_checks_named_pre_paste_pattern_friend_families() {
    use FriendFamilyUse::{AllInstantiate, GccInstantiates, NeverNamed, OnlyNamed};
    use kiln_driver::ForwarderReason::Conflict;
    const H: &str = "template<class T> struct H { static legacy::C<T> s; };";
    const H_WITH_METHOD: &str = "template<class T> struct H {
      static legacy::C<T> s; static int g() { return 0; }
    };";
    const H_WITH_POINTER: &str =
        "template<class T> struct H { static constexpr legacy::C<T>* p = nullptr; };";
    const H_WITH_INLINE: &str = "template<class T> struct H { static inline legacy::C<T> s{}; };";
    for (moved, friend, name) in [
        ("int f(int) { return 1; }", "friend int f(int);", "f"),
        ("int f(int) { return 1; }", "friend int f(T);", "f"),
        ("int f(int);", "friend int f(int) { return 2; }", "f"),
        ("template<class U> int t(U) { return 1; }", "template<class U> friend int t(U);", "t"),
    ] {
        let header = format!("namespace legacy {{ template<class T> struct C {{ {friend} }}; }}");
        let written_friend = offset(&header, &format!("{name}("));
        for (outer, use_class, family_use) in [
            ("", "", NeverNamed),
            (H, "H<int>* h;", NeverNamed),
            ("", "template<class T> struct Other {}; Other<int> other;", NeverNamed),
            ("", "using A = legacy::C<int>; A *p;", OnlyNamed),
            ("", "template<class T> struct legacy::C<T*> {};", OnlyNamed),
            (H_WITH_POINTER, "H<int> h;", OnlyNamed),
            (H, "H<int> h;", GccInstantiates),
            (H, "constexpr auto size = sizeof(H<int>);", GccInstantiates),
            (H, "extern template struct H<int>;", GccInstantiates),
            (H, "template<class T> struct E : H<T> {}; E<int> e;", GccInstantiates),
            (H_WITH_METHOD, "int y = H<int>::g();", GccInstantiates),
            (
                H,
                "template<class T> int make() { H<T> h; return 0; } int y = make<int>();",
                GccInstantiates,
            ),
            (H, "void u() { H<int> h; }", GccInstantiates),
            (H, "template<class T> legacy::C<T> H<T>::s; H<int> h;", GccInstantiates),
            (H_WITH_INLINE, "H<int> h;", GccInstantiates),
            ("", "legacy::C<int> use_class;", AllInstantiate),
            ("", "using A = legacy::C<int>; A use_class;", AllInstantiate),
            (
                "",
                "template<class U, int = sizeof(U)> struct D {}; D<legacy::C<int>> d;",
                AllInstantiate,
            ),
            ("", "template struct legacy::C<int>;", AllInstantiate),
        ] {
            let source = format!(
                "#include \"lookup.h\"\nnamespace legacy {{ {moved} }}\n\
                 namespace legacy {{ /*paste*/ }}\n{outer}\n{use_class}"
            );
            let sources = Sources::new(&header, &source);
            for compat in ["19", "22"] {
                for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                    sources.check_with_record_scope(compat, &["-std=c++20"], scope, |fe| {
                        let preview = driver_split_forwarder(fe, &source, name);
                        if family_use == NeverNamed {
                            assert!(preview.is_ok(), "{preview:?}\n{header}\n{source}");
                            return;
                        }
                        let Err(Conflict { with }) = preview else {
                            panic!("{preview:?}\n{header}\n{source}");
                        };
                        let decl = fe.ast.decls.get(with);
                        let (file, offset) = fe.sm.offset_of(decl.loc()).unwrap();
                        assert_eq!(decl.kind(), DeclKind::Friend);
                        assert_eq!(
                            Path::new(fe.sm.file_name(file)).file_name().unwrap(),
                            "lookup.h"
                        );
                        assert_eq!(offset, written_friend, "{header}\n{source}");
                    });
                }
            }
            check_pattern_friend_native_edit(
                &sources,
                &split_forwarder_edit(&source, name),
                family_use == AllInstantiate,
                matches!(family_use, GccInstantiates | AllInstantiate),
            );
        }
    }
}

#[test]
fn driver_forwarder_preserves_unrelated_detached_pattern_friends() {
    for (scope, moved, friend, name) in [
        ("legacy", "int f(int);", "friend int f(char) { return 2; }", "f"),
        ("legacy", "int f(int);", "friend int f(T, int);", "f"),
        ("other", "int f(int);", "friend int f(int) { return 2; }", "f"),
        (
            "legacy",
            "template<class U> int t(U*) { return 1; }",
            "template<class U> friend int t(U);",
            "t",
        ),
    ] {
        let header = format!("namespace {scope} {{ template<class T> struct C {{ {friend} }}; }}");
        let source = format!(
            "#include \"lookup.h\"\nnamespace legacy {{ {moved} }}\n\
             namespace legacy {{ /*paste*/ }}\n{scope}::C<int> c;"
        );
        let sources = Sources::new(&header, &source);
        for compat in ["19", "22"] {
            for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                sources.check_with_record_scope(compat, &["-std=c++20"], scope, |fe| {
                    let preview = driver_split_forwarder(fe, &source, name);
                    assert!(preview.is_ok(), "{preview:?}\n{header}\n{source}");
                });
            }
        }
        check_pattern_friend_native_edit(
            &sources,
            &split_forwarder_edit(&source, name),
            false,
            false,
        );
    }
}

#[test]
fn driver_forwarder_preserves_unrelated_friend_bindings() {
    let first = "int f(int) { return 1; }";
    let primary = "template<class T> int t(T) { return 1; }";
    for (moved, retained, name) in [
        (first, "", "f"),
        (first, "template<class T> struct C { friend int f(char); };", "f"),
        (first, "template<class T> struct C { friend int f(T); };", "f"),
        (first, "namespace nested { template<class T> struct C { friend int f(int); }; }", "f"),
        (first, "template<class T> struct C { friend int ::other::f(int); };", "f"),
        ("int f(int) { return 1; } template<class T> struct C { friend int f(int); };", "", "f"),
        (
            primary,
            "template<class T> int t(T*) { return 2; } struct C { friend int t<>(int*); };",
            "t",
        ),
        (
            primary,
            "template<class T> int t(T*) { return 2; } template<class U> struct C { friend int t<>(U); };",
            "t",
        ),
    ] {
        let source = format!(
            "namespace legacy {{ {moved} }}\nnamespace other {{ int f(int); }}\nnamespace legacy {{ /*paste*/ {retained} }}"
        );
        for compat in ["19", "22"] {
            let sources = Sources::new("", &source);
            sources.check(compat, |fe| {
                let preview = driver_split_forwarder(fe, &source, name);
                assert!(preview.is_ok(), "{preview:?}\n{source}");
            });
            replay_split_forwarder(&sources, compat, &source, name, None);
        }
    }
}

#[test]
fn driver_forwarder_checks_unqualified_friend_template_ids_in_descendant_namespaces() {
    use kiln_driver::ForwarderReason::Conflict;
    const ERROR: &str = "no function template matches function template specialization";
    for (body, written) in [
        ("struct C { friend int t<>(int); };", Some("t<>(int);")),
        ("namespace inner { struct C { friend int t<int>(int); }; }", Some("t<int>(int);")),
        ("template<class T> int t(T*); struct C { friend int t<>(int*); };", None),
        ("struct C { friend int ::legacy::t<>(int); };", None),
    ] {
        let source = format!(
            "namespace legacy {{ template<class T> int t(T) {{ return 1; }} }}\n\
             namespace legacy {{ /*paste*/ namespace nested {{ {body} }} }}"
        );
        for compat in ["19", "22"] {
            let sources = Sources::new("", &source);
            sources.check(compat, |fe| {
                let preview = driver_split_forwarder(fe, &source, "t");
                if let Some(written) = written {
                    let Err(Conflict { with }) = preview else { panic!("{preview:?}\n{source}") };
                    assert_eq!(fe.ast.decls.get(with).kind(), DeclKind::Friend);
                    assert_eq!(fe.ast.decls.get(with).loc(), at(fe, &source, written));
                } else {
                    assert!(preview.is_ok(), "{preview:?}\n{source}");
                }
            });
            let requalified = source.replace("::legacy::t", "::dest::t");
            replay_split_forwarder(&sources, compat, &requalified, "t", written.map(|_| ERROR));
        }
    }
}

#[test]
fn driver_forwarder_preserves_a_direct_primary_in_the_friends_namespace() {
    const TEMPLATE: &str = "template<class T> int t(T) { return 1; }";
    let source = format!(
        "namespace legacy {{ {TEMPLATE}\n\
         namespace nested {{ /*move*/ struct C {{ friend int t<>(int); }}; }}\n\
         /*paste*/ }}"
    );
    for compat in ["19", "22"] {
        let sources = Sources::new("", &source);
        sources.check(compat, |fe| {
            let legacy = opening(fe, "main.cpp", "legacy");
            let nested = NsRef::Real(opening(fe, "main.cpp", "nested"));
            let name = ident(fe, "t");
            let ast = fe.ast;
            let primary = ast.lookup_local(legacy, name).single().unwrap();
            let scope = NsRef::Real(legacy);
            let cf = NsCounterfactual {
                add: &[(nested, primary)],
                remove: &[(scope, primary)],
                ..Default::default()
            };
            let placements = [(primary, at(fe, &source, "/*move*/"))];
            let session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf,
                &placements,
            )
            .unwrap();
            let path = symbols(fe, ["legacy", "nested"]);
            let spec = forwarder(fe, &source, "/*paste*/", scope, &path, name);
            let preview = kiln_driver::forwarder_admissible(&session, &spec);
            assert!(preview.is_ok(), "{preview:?}\n{source}");
        });
        let edited = source
            .replace(TEMPLATE, "")
            .replace("/*move*/", TEMPLATE)
            .replace("/*paste*/", "using ::legacy::nested::t;")
            + "\nint main() {}";
        clang(&sources, compat, &edited, None);
    }
}

#[test]
fn driver_forwarder_reports_each_retained_explicit_instantiation() {
    use kiln_ast::templates::SpecKind::{
        ExplicitInstantiationDeclaration, ExplicitInstantiationDefinition,
    };
    use kiln_driver::ForwarderReason::Conflict;
    for (retained, at_conflict, kind) in [
        ("/*paste*/ template int t<int>(int);", "t(T)", ExplicitInstantiationDefinition),
        ("/*paste*/ template int t(char);", "t(T)", ExplicitInstantiationDefinition),
        (
            "/*paste*/ extern template int t<int>(int);",
            "t<int>(int);",
            ExplicitInstantiationDeclaration,
        ),
        ("template int t<int>(int); /*paste*/", "t(T)", ExplicitInstantiationDefinition),
    ] {
        let source = format!(
            "namespace legacy {{ template<class T> int t(T) {{ return 1; }} }}\nnamespace legacy {{ {retained} }}"
        );
        for compat in ["19", "22"] {
            let sources = Sources::new("", &source);
            sources.check(compat, |fe| {
                let preview = driver_split_forwarder(fe, &source, "t");
                let Err(Conflict { with }) = preview else { panic!("{preview:?}\n{source}") };
                let ast = fe.ast;
                let moved = opening(fe, "main.cpp", "legacy");
                let retained = ast
                    .namespace_defs()
                    .map(|def| def.decl)
                    .find(|&decl| decl != moved && ast.first(decl) == moved)
                    .unwrap();
                assert_eq!(ast.decls.get(with).kind(), DeclKind::Function);
                assert_eq!(ast.decls.get(with).loc(), at(fe, &source, at_conflict));
                assert_eq!(ast.decls.lexical_ctx(with), Some(retained));
                let (_, spec) = ast.spec_info(with).unwrap();
                assert_eq!(spec.kind, kind);
                assert_eq!(ast.decls.get(spec.template).kind(), DeclKind::FunctionTemplate);
                assert_eq!(ast.decls.lexical_ctx(spec.template), Some(moved));
            });
            replay_split_forwarder(&sources, compat, &source, "t", Some("explicit instantiation"));
        }
    }
}

#[test]
fn driver_forwarder_reports_the_retained_default_argument_declaration() {
    use kiln_driver::ForwarderReason::Conflict;
    let source = "namespace legacy { int f(int); }\nnamespace legacy { /*paste*/ int f(int = 0); }";
    for compat in ["19", "22"] {
        let sources = Sources::new("", source);
        sources.check(compat, |fe| {
            let preview = driver_split_forwarder(fe, source, "f");
            let Err(Conflict { with }) = preview else { panic!("{preview:?}\n{source}") };
            let ast = fe.ast;
            assert_eq!(ast.decls.get(with).loc(), at(fe, source, "f(int = 0)"));
            let function = ast.decls.function(with).unwrap();
            let param = ast.lists.at::<DeclId>(function.params, 0).unwrap();
            assert!(ast.decls.param(param).unwrap().default_arg.is_some());
            let first = ast.first(with);
            assert_ne!(with, first);
            assert_eq!(ast.decls.get(first).loc(), at(fe, source, "f(int);"));
        });
        replay_split_forwarder(
            &sources,
            compat,
            source,
            "f",
            Some("conflicts with target of using declaration"),
        );
    }
}

#[test]
fn driver_forwarder_keeps_real_chain_steps_and_refuses_a_destination_using() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    for receiver_using in ["", "using ::other::f;"] {
        let source = format!(
            "namespace origin {{ int f(int); }}
namespace other {{ int f(char); }}
namespace legacy {{ using ::origin::f; }}
namespace legacy {{ /*paste*/ {receiver_using} }}
"
        );
        for compat in ["19", "22"] {
            Sources::new("", &source).check(compat, |fe| {
                let legacy = opening(fe, "main.cpp", "legacy");
                let path = symbols(fe, ["dest"]);
                let base = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[legacy],
                    path[0],
                    &[],
                )
                .unwrap();
                let proposed =
                    forwarder(fe, &source, "/*paste*/", NsRef::Real(legacy), &path, ident(fe, "f"));
                let preview = forwarder_admissible(&base, &proposed);
                if receiver_using.is_empty() {
                    let preview = preview.unwrap();
                    let [(decl, steps)] = preview.brought.as_slice() else { panic!("{preview:?}") };
                    let [step] = steps.as_slice() else { panic!("{preview:?}") };
                    assert_eq!(
                        fe.ast.enclosing_namespace_by_ctx(*decl),
                        opening(fe, "main.cpp", "origin"),
                    );
                    assert_eq!(fe.ast.decls.get(step.decl).kind(), DeclKind::Using);
                    assert!(!step.key.is_empty());
                    assert_eq!(
                        base.with_forwarders(&[proposed]).unwrap().forwarders()[0].preview,
                        preview
                    );
                } else {
                    assert!(
                        matches!(preview, Err(R::Unproved(U::RealUsing { .. }))),
                        "{preview:?}"
                    );
                }
            });
        }
    }
}

#[test]
fn driver_forwarder_counts_conflicts_with_statements_in_slice_order() {
    use kiln_driver::{ForwarderReason as R, ForwarderRefusal, ForwarderUnproved as U};
    let source = "namespace legacy { int f(int); }
namespace legacy { /*first*/ }
namespace legacy { int f(char); }
namespace legacy { /*second*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let openings: Vec<_> = fe.ast.namespace_defs().map(|def| def.decl).collect();
            let path = symbols(fe, ["dest"]);
            let legacy = NsRef::Real(openings[0]);
            let name = ident(fe, "f");
            let first = forwarder(fe, source, "/*first*/", legacy, &path, name);
            let second = forwarder(fe, source, "/*second*/", legacy, &path, name);
            let base = || {
                RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[openings[0], openings[2]],
                    path[0],
                    &[],
                )
                .unwrap()
            };
            let refusal = base().with_forwarders(&[first, second]).unwrap_err();
            assert_eq!(
                refusal,
                ForwarderRefusal { index: 1, reason: R::Unproved(U::OtherForwarder { index: 0 }) },
            );
            let admitted = base().with_forwarders(&[second, second]).unwrap();
            assert_eq!(admitted.forwarders()[0].preview.brought.len(), 2);
            assert_eq!(admitted.forwarders()[0].preview, admitted.forwarders()[1].preview);
        });
    }
}

#[test]
fn driver_forwarder_rejects_qualifier_routes_poison_and_standard_library_scope() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    let source = "namespace origin { int f(int); }
namespace alias = origin;
struct Class {};
namespace through { using namespace origin; }
namespace unnamed { namespace { int f(char); } }
namespace one { int n; }
namespace two { int n; }
namespace ambiguous { using namespace one; using namespace two; }
namespace legacy {
    int unrelated();
    /*cut*/
}
namespace std { /*std*/ }
#pragma GCC poison dest
namespace legacy { /*poison*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let std = NsRef::Real(opening(fe, "main.cpp", "std"));
            let session = driver_split(fe, source, "/*cut*/", SplitSide::Moved);
            let decide = |spot, scope, q, name| {
                let path = symbols(fe, [q]);
                forwarder_admissible(
                    &session,
                    &forwarder(fe, source, spot, scope, &path, ident(fe, name)),
                )
            };
            for q in ["alias", "Class"] {
                assert_eq!(decide("/*cut*/", legacy, q, "f"), Err(R::Unproved(U::Qualifier)));
            }
            assert_eq!(decide("/*cut*/", legacy, "missing", "f"), Err(R::NamesNothing));
            for q in ["origin", "through", "unnamed"] {
                assert!(
                    matches!(decide("/*cut*/", legacy, q, "f"), Err(R::NonRestoring { .. })),
                    "{q}"
                );
            }
            assert_eq!(
                decide("/*cut*/", legacy, "ambiguous", "n"),
                Err(R::Unproved(U::AmbiguousName)),
            );
            assert_eq!(decide("/*std*/", std, "dest", "unrelated"), Err(R::Unproved(U::StdScope)));
            assert_eq!(
                decide("/*poison*/", legacy, "dest", "unrelated"),
                Err(R::Unproved(U::Poisoned(symbols(fe, ["dest"])[0]))),
            );
            assert!(decide("/*cut*/", legacy, "dest", "unrelated").is_ok());
        });
    }
}

#[test]
fn driver_forwarder_filters_real_using_and_declarator_roles() {
    use kiln_driver::respell_admissible;
    let source = "namespace legacy {
    int f(int);
    /*cut*/
    int f(char);
}
namespace using_site { using legacy::f; }
int legacy::f(int) { return 1; }
int legacy::f(char) { return 2; }
int call() { return legacy::f(0); }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let path = symbols(fe, ["dest"]);
            let session = driver_split(fe, source, "/*cut*/", SplitSide::Moved)
                .with_forwarders(&[forwarder(fe, source, "/*cut*/", legacy, &path, ident(fe, "f"))])
                .unwrap();
            let tu = NsRef::Real(fe.ast.tu);
            for (needle, role) in [("f; }", RefRole::UsingDecl), ("f(int) {", RefRole::Redecl)] {
                let row = expression_at(fe, source, needle, role);
                assert_eq!(
                    respell_admissible(&session, row, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{needle}",
                );
                if role == RefRole::Redecl {
                    assert_eq!(
                        respell_admissible(&session, row, 1, NsRef::New(0), false),
                        Ok(path.to_vec())
                    );
                }
            }
            for (needle, role) in [("f(char) {", RefRole::Redecl), ("f(0)", RefRole::Expr)] {
                let row = expression_at(fe, source, needle, role);
                assert_eq!(
                    respell_admissible(&session, row, 0, tu, false),
                    Ok(Vec::new()),
                    "{needle}"
                );
            }
        });
    }
}

#[test]
fn driver_lazy_forwarder_admission_uses_the_same_gate_and_refuses_other_queries() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    let source = "namespace dest { int f(int); }
namespace legacy { using ::dest::f; /*paste*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let path = symbols(fe, ["dest"]);
            let stmt = forwarder(fe, source, "/*paste*/", legacy, &path, ident(fe, "f"));
            let ast = fe.ast;
            let using = ast
                .decls
                .ids()
                .find(|&decl| ast.decls.get(decl).kind() == DeclKind::Using)
                .unwrap();
            let pp = fe.pp.record().unwrap();
            let base = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            assert!(matches!(
                forwarder_admissible(&base, &stmt),
                Err(R::Unproved(U::RealUsing { .. }))
            ));
            let specs = [stmt];
            let invalid = NsCounterfactual { synthetic: &specs, ..Default::default() };
            let invalid = RequalSession::new(ast, fe.sm, pp, &invalid);
            assert_eq!(invalid.projected_namespace(legacy), Err(RequalReason::Forwarder));
            assert_eq!(invalid.projected_owner(using), Err(RequalReason::Forwarder));
            assert_eq!(
                invalid.header_site(at(fe, source, "/*paste*/")),
                Err(RequalReason::Forwarder)
            );
            let removed = [(legacy, using)];
            let cf = NsCounterfactual { remove: &removed, ..Default::default() };
            let eager = RequalSession::new(ast, fe.sm, pp, &cf).with_forwarders(&specs).unwrap();
            let lazy_cf = NsCounterfactual { synthetic: &specs, ..cf };
            let lazy = RequalSession::new(ast, fe.sm, pp, &lazy_cf);
            assert_eq!(lazy.forwarders(), eager.forwarders());
            assert_eq!(lazy.projected_namespace(legacy), eager.projected_namespace(legacy));
        });
    }
}

#[test]
fn driver_forwarder_restores_qualified_template_id_recognition() {
    use kiln_driver::{TemplateIdObserver, template_id_parse_admissible};
    let source = "namespace legacy {
    template<class T> constexpr int impl(T) { return 6; }
    /*cut*/
    static_assert(legacy::impl<char>('a') == 6);
}
";
    for compat in ["19", "22"] {
        Sources::new("", source).check_with_args(
            compat,
            &["-std=c++20", "-fkiln-written-ref-keys"],
            |fe| {
                let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
                let row = expression_at(fe, source, "impl<char>", RefRole::Expr);
                let path = symbols(fe, ["dest"]);
                let spec = forwarder(fe, source, "/*cut*/", legacy, &path, ident(fe, "impl"));
                let session = driver_split(fe, source, "/*cut*/", SplitSide::Moved);
                assert!(
                    template_id_parse_admissible(&session, row, TemplateIdObserver::CXX20).is_err()
                );
                let session = session.with_forwarders(&[spec]).unwrap();
                assert_eq!(
                    template_id_parse_admissible(&session, row, TemplateIdObserver::CXX20),
                    Ok(())
                );
            },
        );
    }
}

#[test]
fn driver_forwarder_checks_external_directive_routes_after_the_other_gates() {
    use kiln_driver::forwarder_admissible;
    use kiln_driver::{AddedUsingDirective, ForwarderReason as R, ForwarderUnproved as U};
    let source = "namespace legacy {}
namespace legacy {
    int f(int);
    /*cut*/
    int keep();
}
namespace outside { /*external*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let open = fe.ast.namespace_defs().nth(1).unwrap().decl;
            let legacy_path = symbols(fe, ["legacy"]);
            let dest = symbols(fe, ["dest"]);
            let offset = at(fe, source, "/*cut*/");
            let segments = [
                kiln_driver::OpeningWrapSegment {
                    opening: open,
                    start: None,
                    end: Some(offset),
                    side: SplitSide::Moved,
                },
                kiln_driver::OpeningWrapSegment {
                    opening: open,
                    start: Some(offset),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let proposed = forwarder(fe, source, "/*cut*/", legacy, &dest, ident(fe, "f"));
            for outside in [true, false] {
                let (at, side) = if outside {
                    (at(fe, source, "/*external*/"), None)
                } else {
                    (offset, Some(BoundarySide::EndsSegment))
                };
                let directive = AddedUsingDirective {
                    at,
                    written: &legacy_path,
                    target: &legacy_path,
                    rooted: true,
                    at_boundary: side,
                };
                let session = RequalSession::with_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[open],
                    &segments,
                    dest[0],
                    &[directive],
                )
                .unwrap();
                let preview = forwarder_admissible(&session, &proposed);
                if outside {
                    assert_eq!(preview, Err(R::Unproved(U::InsertedDirectiveRoute)));
                } else {
                    assert!(preview.is_ok(), "{preview:?}");
                }
            }
        });
    }
}

#[test]
fn driver_forwarder_refuses_a_forwarded_qualifier_result() {
    use kiln_driver::{ForwarderReason as R, ForwarderRefusal, ForwarderUnproved as U};
    let source = "namespace legacy {
    int f(int);
    /*cut*/
    int keep();
}
namespace outside { /*paste*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let legacy = NsRef::Real(opening(fe, "main.cpp", "legacy"));
            let outside = NsRef::Real(opening(fe, "main.cpp", "outside"));
            let dest_path = symbols(fe, ["dest"]);
            let legacy_path = symbols(fe, ["legacy"]);
            let name = ident(fe, "f");
            let original = forwarder(fe, source, "/*cut*/", legacy, &dest_path, name);
            let chains = forwarder(fe, source, "/*paste*/", outside, &legacy_path, name);
            let session = driver_split(fe, source, "/*cut*/", SplitSide::Moved);
            assert_eq!(
                session.with_forwarders(&[original, chains]).unwrap_err(),
                ForwarderRefusal {
                    index: 1,
                    reason: R::Unproved(U::ThroughForwarder { index: 0 })
                },
            );
        });
    }
}

#[test]
fn driver_forwarder_requires_the_complete_textual_observer() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    let source = "namespace legacy { int f(int); }\nnamespace legacy { /*paste*/ }";
    let inputs = Sources::new("", source);
    for compat in ["19", "22"] {
        for (refs, tokens) in [(false, true), (true, false), (true, true)] {
            let mut opts = FrontEndOptions::default();
            opts.pp_record = true;
            opts.decl_extents = true;
            opts.written_refs = refs;
            opts.token_table = tokens;
            // Verification enables written references even when the caller omitted them.
            opts.environment =
                kiln_driver::env::Environment::fixed([("KILN_VERIFY_WRITTEN_REFS", "0")]);
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                inputs.0.join("main.cpp").display().to_string(),
            ];
            let report = run_front_end("kiln++", &args, opts, |fe| {
                let legacy = opening(fe, "main.cpp", "legacy");
                let path = symbols(fe, ["dest"]);
                let stmt =
                    forwarder(fe, source, "/*paste*/", NsRef::Real(legacy), &path, ident(fe, "f"));
                let pp = fe.pp.record().unwrap();
                let session = if refs && tokens {
                    RequalSession::with_retained_openings(
                        fe.ast,
                        fe.sm,
                        pp,
                        &[legacy],
                        path[0],
                        &[],
                    )
                    .unwrap()
                } else {
                    RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE)
                };
                let preview = forwarder_admissible(&session, &stmt);
                if refs && tokens {
                    assert!(preview.is_ok(), "{preview:?}");
                } else {
                    assert_eq!(preview, Err(R::Unproved(U::Observer)));
                }
            })
            .unwrap();
            assert_eq!(report.errors, 0);
            assert!(report.value.is_some());
        }
    }
}

#[test]
fn driver_forwarder_refuses_an_unrelated_function_moved_into_its_scope() {
    use kiln_driver::{ForwarderReason as R, ForwarderUnproved as U, forwarder_admissible};
    let src = "namespace dest { /*outgoing*/ }
namespace other { int f(int); }
namespace legacy { int f(int); /*incoming*/ /*forward*/ }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let other = opening(fe, "main.cpp", "other");
            let dest = opening(fe, "main.cpp", "dest");
            let name = ident(fe, "f");
            let moved = ast.lookup_local(legacy, name).single().unwrap();
            let unrelated = ast.lookup_local(other, name).single().unwrap();
            let path = symbols(fe, ["dest"]);
            let spec = forwarder(fe, src, "/*forward*/", NsRef::Real(legacy), &path, name);
            let added = [(NsRef::Real(dest), moved), (NsRef::Real(legacy), unrelated)];
            let removed = [(NsRef::Real(legacy), moved), (NsRef::Real(other), unrelated)];
            let positions =
                [(moved, at(fe, src, "/*outgoing*/")), (unrelated, at(fe, src, "/*incoming*/"))];
            for (n, expected) in [(1, None), (2, Some(R::Unproved(U::MovedIn { decl: unrelated })))]
            {
                let cf = NsCounterfactual {
                    add: &added[..n],
                    remove: &removed[..n],
                    ..Default::default()
                };
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &positions[..n],
                )
                .unwrap();
                assert_eq!(forwarder_admissible(&session, &spec).err(), expected);
            }
        });
    }
}

#[test]
fn driver_forwarder_preserves_its_paste_position_and_frozen_overloads() {
    use kiln_driver::respell_admissible;
    let src = "constexpr int f(int) { return 0; }
namespace legacy { constexpr int f(long) { return 1; } }
namespace legacy {
    constexpr int early() { return f(0L); }
    /*paste*/
    constexpr int middle() { return f(1L); }
}
namespace legacy { constexpr int f(int) { return 2; } }
namespace legacy { constexpr int late() { return f(2); } }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let legacy: Vec<_> = fe.ast.namespace_defs().map(|def| def.decl).collect();
            let path = symbols(fe, ["dest"]);
            let name = ident(fe, "f");
            let spec = forwarder(fe, src, "/*paste*/", NsRef::Real(legacy[0]), &path, name);
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy[0], legacy[2]],
                path[0],
                &[],
            )
            .unwrap()
            .with_forwarders(&[spec])
            .unwrap();
            assert_eq!(session.forwarders()[0].preview.brought.len(), 1);
            for (needle, accepts) in [("f(0L)", false), ("f(1L)", true), ("f(2)", false)] {
                let row = expression_at(fe, src, needle, RefRole::Expr);
                assert_eq!(
                    respell_admissible(&session, row, 0, NsRef::Real(fe.ast.tu), false).is_ok(),
                    accepts,
                    "{needle}",
                );
            }
        });
    }
}

#[test]
fn driver_forwarder_makes_a_prospective_moved_nominee_nonempty() {
    use kiln_driver::SplitNomineeEmptiness;
    let src = "namespace legacy { namespace inner { int f(int); } }
namespace legacy { namespace inner { /*paste*/ } }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let [_, inner, moved, _] =
                ast.namespace_defs().map(|def| def.decl).collect::<Vec<_>>().try_into().unwrap();
            let [dest, legacy, inner_name] = symbols(fe, ["dest", "legacy", "inner"]);
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved],
                dest,
                &[],
            )
            .unwrap();
            assert_eq!(session.split_nominee_emptiness(inner), Ok(SplitNomineeEmptiness::Empty));
            let scope = NsRef::New(1);
            assert_eq!(session.projected_namespace(scope).unwrap().name, Some(inner_name));
            let path = [legacy, inner_name];
            let stmt = forwarder(fe, src, "/*paste*/", scope, &path, ident(fe, "f"));
            let session = session.with_forwarders(&[stmt]).unwrap();
            assert_eq!(
                session.split_nominee_emptiness(inner),
                Ok(SplitNomineeEmptiness::Forwarder(0))
            );
        });
    }
}

#[test]
fn driver_forwarder_distinguishes_new_namespace_from_nonrestoring_function() {
    use kiln_driver::{ForwarderReason as R, forwarder_admissible};
    let src = "namespace origin { int f(int); }
namespace holder { int marker; }
/*paste*/
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let holder = opening(fe, "main.cpp", "holder");
            let marker = ast.lookup_local(holder, ident(fe, "marker")).single().unwrap();
            let [fresh, origin] = symbols(fe, ["fresh", "origin"]);
            let scope = NsRef::New(0);
            let cf = NsCounterfactual {
                new_ns: &[NewNs { parent: NsRef::Real(ast.tu), name: fresh, inline: false }],
                add: &[(scope, marker)],
                remove: &[(NsRef::Real(holder), marker)],
                ..Default::default()
            };
            let placements = [(marker, at(fe, src, "/*paste*/"))];
            let session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf,
                &placements,
            )
            .unwrap();
            let path = [origin];
            let spec = forwarder(fe, src, "/*paste*/", scope, &path, ident(fe, "f"));
            assert_eq!(forwarder_admissible(&session, &spec), Err(R::RenameForwarder));
        });
    }
}
