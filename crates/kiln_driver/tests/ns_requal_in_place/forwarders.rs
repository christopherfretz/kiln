//! Synthetic using-declaration overlay at each positional lookup entry point.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{
    BoundarySide, Forwarded, PositionedLookup, SplitSegment, SplitSide, SplitUsingDirective,
    SyntheticUsing,
};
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
            assert_eq!(check(&cf), Err(RequalReason::NoEvidence));
        });
    }
}
