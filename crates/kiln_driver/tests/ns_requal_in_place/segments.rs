//! Ordered in-place wrap segments for namespace-split projection (WP-4710).

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef, NsViewError, SplitSegment};
use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    AddedUsingDirective, BoundarySide, LanguageLinkage, LinkageLang, MemberDeclaratorForm,
    OpeningWrapSegment, RequalReason, RequalSession, SplitSegmentRefusal, SplitSide,
    UnchangedDeclarator, respell_admissible, respell_admissible_projected,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

fn file_id(fe: &FrontEnd<'_, '_>, name: &str) -> FileId {
    fe.ast
        .namespace_defs()
        .find_map(|n| {
            let (fid, _) = fe.sm.offset_of(n.namespace_kw)?;
            Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == name).then_some(fid)
        })
        .unwrap_or_else(|| panic!("missing file {name}"))
}

fn loc_in(fe: &FrontEnd<'_, '_>, fid: FileId, offset: u32) -> Loc {
    fe.sm.loc(fid, offset)
}

fn find_loc(fe: &FrontEnd<'_, '_>, fid: FileId, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.find(needle).unwrap()).unwrap();
    fe.sm.loc(fid, offset)
}

fn expr_at(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    needle: &str,
    offset_in_needle: usize,
) -> WrittenRefId {
    let offset = u32::try_from(source.find(needle).unwrap() + offset_in_needle).unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), offset);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Expr && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing expr row for {needle}"))
}

fn redecl_at_first(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    needle: &str,
    name_offset: usize,
) -> WrittenRefId {
    let offset = u32::try_from(source.find(needle).unwrap() + name_offset).unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), offset);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing declarator row for {needle}"))
}

fn seg(
    opening: DeclId,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start, end, side }
}

const VFS_HEADER: &str = "#pragma once\n\
template<class T> struct Box { T value; };\n\
namespace legacy {\n\
int outside() { return 0; }\n\
int stays() { return 0; }\n\
namespace vfs {\n\
int moving() { return 0; }\n\
Box<int> f();\n\
}\n\
}\n\
namespace legacy { int other_mover() { return 0; } }\n";

const VFS_MAIN: &str = "#include \"lookup.h\"\n\
using namespace legacy;\n\
Box<int> vfs::f() { return {7}; }\n\
int main() { return vfs::f().value - 7 + outside() + stays(); }\n";

fn assert_vfs_admitted_forms(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    f: WrittenRefId,
    old_view: NsRef,
    ctx: &str,
) {
    let legacy = fe.ast.symbols().intern("legacy");
    let vfs_sym = fe.ast.symbols().intern("vfs");
    let span_offsets =
        |span: Span| (fe.sm.offset_of(span.lo).unwrap().1, fe.sm.offset_of(span.hi).unwrap().1);
    let unrooted = respell_namespace_declarator_admissible(session, f, 1, old_view, Unrooted)
        .unwrap_or_else(|e| panic!("{ctx}, unrooted: {e:?}"));
    assert_eq!(unrooted.namespace_prefix, [legacy, vfs_sym]);
    assert_eq!(span_offsets(unrooted.declarator_id), (53, 59));
    assert_eq!(unrooted.trailing_return, None);

    let paren =
        respell_namespace_declarator_admissible(session, f, 1, old_view, ParenthesizedRooted)
            .unwrap_or_else(|e| panic!("{ctx}, paren: {e:?}"));
    assert_eq!(paren.namespace_prefix, [legacy, vfs_sym]);
    assert_eq!(span_offsets(paren.declarator_id), (53, 59));
    assert_eq!(paren.trailing_return, None);

    let trailing = respell_namespace_declarator_admissible(session, f, 1, old_view, TrailingReturn)
        .unwrap_or_else(|e| panic!("{ctx}, trailing: {e:?}"));
    assert_eq!(trailing.namespace_prefix, [legacy, vfs_sym]);
    assert_eq!(span_offsets(trailing.declarator_id), (53, 59));
    let (ty_span, at_loc) = trailing.trailing_return.unwrap();
    assert_eq!(span_offsets(ty_span), (44, 52));
    assert_eq!(fe.sm.offset_of(at_loc).unwrap().1, 61);
}

fn assert_vfs_clang_oracles(sources: &Sources, compat: &str) {
    let post_header = "\
#pragma once
template<class T> struct Box { T value; };
namespace mason {
int outside() { return 0; }
}
namespace legacy {
int stays() { return 0; }
}
namespace mason {
namespace vfs {
int moving() { return 0; }
}
}
namespace legacy {
namespace vfs {
Box<int> f();
}
}
namespace mason {
namespace vfs {
}
}
namespace mason { int other_mover() { return 0; } }
";
    std::fs::write(sources.0.join("post_lookup.h"), post_header).unwrap();
    let base_main = "\
#include \"post_lookup.h\"
using namespace legacy;
using namespace ::mason;
DEF
int main() { return legacy::vfs::f().value - 7 + outside() + stays(); }
";
    for admitted in [
        "Box<int> legacy::vfs::f() { return {7}; }",
        "Box<int> (::legacy::vfs::f)() { return {7}; }",
        "auto ::legacy::vfs::f() -> Box<int> { return {7}; }",
    ] {
        clang(sources, compat, &base_main.replace("DEF", admitted), None);
    }
    clang(
        sources,
        compat,
        &base_main.replace("DEF", "Box<int> vfs::f() { return {7}; }"),
        Some("ambiguous"),
    );
    clang(
        sources,
        compat,
        &base_main.replace("DEF", "Box<int> ::legacy::vfs::f() { return {7}; }"),
        Some("error"),
    );
}

fn vfs_handles(fe: &FrontEnd<'_, '_>) -> (DeclId, DeclId, DeclId, WrittenRefId, Loc) {
    let ast = fe.ast;
    let legacy = ast.symbols().intern("legacy");
    let hdr = file_id(fe, "lookup.h");
    let main_fid = fe.main_file.unwrap();
    let mixed = ast
        .namespace_defs()
        .find(|n| fe.sm.offset_of(n.namespace_kw) == Some((hdr, 56)))
        .unwrap()
        .decl;
    let whole = ast
        .namespace_defs()
        .find(|n| {
            n.decl != mixed
                && n.parent == ast.tu
                && ast.decls.get(n.decl).name().as_ident() == Some(legacy)
        })
        .unwrap()
        .decl;
    let vfs = opening(fe, "lookup.h", "vfs");
    let f = ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == RefRole::Redecl && r.range.lo == loc_in(fe, main_fid, 58)).then_some(id)
        })
        .expect("missing declarator row at main.cpp offset 58");
    let hdr_base = fe.sm.entry_bounds(ast.namespace_def(mixed).unwrap().lbrace).unwrap().0;
    (mixed, whole, vfs, f, hdr_base)
}

#[test]
fn downstream_vfs_repro_exact_offsets_and_whole_opening_contrast() {
    assert_eq!(VFS_HEADER.find("namespace legacy {\n").unwrap(), 56);
    assert_eq!(VFS_HEADER.find("int stays()").unwrap(), 103);
    assert_eq!(
        VFS_HEADER.find("int stays() { return 0; }").unwrap() + "int stays() { return 0; }".len(),
        128
    );
    assert_eq!(VFS_HEADER.find("Box<int> f();").unwrap(), 172);
    assert_eq!(VFS_HEADER.find("Box<int> f();").unwrap() + "Box<int> f();".len(), 185);
    assert_eq!(
        VFS_MAIN.find("using namespace legacy;").unwrap() + "using namespace legacy;".len(),
        43
    );

    let sources = Sources::new(VFS_HEADER, VFS_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let (mixed, whole, vfs, f, hdr_base) = vfs_handles(fe);
            let h = |o: u32| hdr_base.with_offset(o);
            let added = AddedUsingDirective {
                at: loc_in(fe, fe.main_file.unwrap(), 43),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let tu = NsRef::Real(ast.tu);
            let old_view = NsRef::Real(ast.primary_context(vfs));

            let segments_matching = [
                seg(mixed, None, Some(h(103)), SplitSide::Moved),
                seg(mixed, Some(h(103)), Some(h(128)), SplitSide::Retained),
                seg(mixed, Some(h(128)), Some(h(172)), SplitSide::Moved),
                seg(mixed, Some(h(172)), Some(h(185)), SplitSide::Retained),
                seg(mixed, Some(h(185)), None, SplitSide::Moved),
                seg(vfs, None, Some(h(172)), SplitSide::Moved),
                seg(vfs, Some(h(172)), Some(h(185)), SplitSide::Retained),
                seg(vfs, Some(h(185)), None, SplitSide::Moved),
                seg(whole, None, None, SplitSide::Moved),
            ];
            let segments_outer_only = [
                seg(mixed, None, Some(h(103)), SplitSide::Moved),
                seg(mixed, Some(h(103)), Some(h(128)), SplitSide::Retained),
                seg(mixed, Some(h(128)), None, SplitSide::Moved),
                seg(vfs, None, Some(h(172)), SplitSide::Moved),
                seg(vfs, Some(h(172)), Some(h(185)), SplitSide::Retained),
                seg(vfs, Some(h(185)), None, SplitSide::Moved),
                seg(whole, None, None, SplitSide::Moved),
            ];

            for (label, edited, segments) in [
                ("matching-roots", [mixed, whole].as_slice(), segments_matching.as_slice()),
                ("matching-with-vfs", [mixed, vfs, whole].as_slice(), segments_matching.as_slice()),
                ("outer-only", [mixed, whole].as_slice(), segments_outer_only.as_slice()),
            ] {
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    edited,
                    segments,
                    mason,
                    &[added],
                )
                .unwrap_or_else(|e| panic!("c{compat}, {label}: {e:?}"));
                assert_eq!(
                    respell_admissible(&session, f, 0, tu, false),
                    Err(R::QualifierUnstable)
                );
                assert_eq!(
                    respell_admissible(&session, f, 1, old_view, true),
                    Err(R::QualifierGlues)
                );
                assert_vfs_admitted_forms(
                    fe,
                    &session,
                    f,
                    old_view,
                    &format!("c{compat}, {label}"),
                );
            }
            assert_vfs_clang_oracles(&sources, compat);
        });
    }
}

/// `using namespace legacy;` with every part of `legacy` moved to `mason`
/// certifies the respelling `using namespace mason;` (`[namespace.udir]/2`),
/// so it keeps nominating the renamed namespace (WP-5136) instead of dangling.
fn assert_legacy_directive_respells_to_mason(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    mason: Symbol,
) {
    let main = loc_in(fe, fe.main_file.unwrap(), 36);
    let legacy_dir = fe
        .ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::UsingDirective && r.range.lo == main).then_some(id))
        .expect("`using namespace legacy;` row");
    for rooted in [false, true] {
        assert_eq!(respell_admissible_projected(session, legacy_dir, 1, rooted), Ok(vec![mason]));
    }
}

#[test]
fn vfs_whole_opening_regressions_and_edited_openings_completeness() {
    let sources = Sources::new(VFS_HEADER, VFS_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let (mixed, whole, vfs, f, hdr_base) = vfs_handles(fe);
            let h = |o: u32| hdr_base.with_offset(o);
            let added = AddedUsingDirective {
                at: loc_in(fe, fe.main_file.unwrap(), 43),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let tu = NsRef::Real(ast.tu);
            let old_view = NsRef::Real(ast.primary_context(vfs));

            // (1) `with_retained_openings` with `selected = [whole]` (`mixed` omitted):
            // documents the silent caller error when `mixed` is omitted from both.
            let whole_only = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[whole],
                mason,
                &[added],
            )
            .unwrap();
            assert_eq!(respell_admissible(&whole_only, f, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&whole_only, f, 1, old_view, true),
                Err(R::QualifierGlues)
            );
            assert_vfs_admitted_forms(
                fe,
                &whole_only,
                f,
                old_view,
                &format!("c{compat}, whole_only"),
            );

            // (2) `with_retained_openings` with `selected = [whole, mixed]`.
            let both_whole = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[whole, mixed],
                mason,
                &[added],
            )
            .unwrap();
            // `legacy` moves wholly to `mason`, and its directive keeps
            // nominating it, so `vfs::f` as written names `mason::vfs::f`
            // (WP-5177) while the stale `old_view` target still refuses.
            assert_legacy_directive_respells_to_mason(fe, &both_whole, mason);
            assert_eq!(respell_admissible(&both_whole, f, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&both_whole, f, 1, old_view, true),
                Err(R::QualifierGlues)
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&both_whole, f, 1, old_view, form),
                    Err(R::QualifierUnstable),
                    "c{compat}, both_whole, {form:?}"
                );
            }

            // (3) Completeness check: `mixed` in `edited_openings` but omitted from `segments`.
            let omitted_from_segments = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[mixed, whole],
                &[seg(whole, None, None, SplitSide::Moved)],
                mason,
                &[added],
            )
            .unwrap_err();
            assert_eq!(
                omitted_from_segments,
                SplitSegmentRefusal {
                    segment: None,
                    opening: Some(mixed),
                    boundary: Some(ast.namespace_def(mixed).unwrap().namespace_kw),
                    decl: None,
                    reason: R::UnsupportedForm,
                }
            );

            // (4) Completeness check: `mixed` in `segments` but omitted from `edited_openings`.
            let omitted_from_edited = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[whole],
                &[
                    seg(whole, None, None, SplitSide::Moved),
                    seg(mixed, None, Some(h(103)), SplitSide::Moved),
                    seg(mixed, Some(h(103)), None, SplitSide::Retained),
                ],
                mason,
                &[added],
            )
            .unwrap_err();
            assert_eq!(omitted_from_edited.segment, Some(1));
            assert_eq!(omitted_from_edited.opening, Some(mixed));
            assert_eq!(omitted_from_edited.reason, R::UnsupportedForm);
        });
    }
}

const SHARED_OFFSET_SRC: &str = "\
namespace legacy {
namespace vfs {
int moving() { return 0; }
int staying() { return 0; }
}
using namespace legacy::vfs;int read() { return moving() + staying(); }
int other() { return moving() + staying(); }
}
int main() { return legacy::read() + legacy::other(); }
";

#[test]
fn shared_offset_boundary_disambiguation_repro() {
    let staying_lo = SHARED_OFFSET_SRC.find("int staying()").unwrap();
    let vfs_rbrace = SHARED_OFFSET_SRC.find("}\nusing").unwrap();
    let read_lo = SHARED_OFFSET_SRC.find("int read()").unwrap();
    let read_hi = read_lo + "int read() { return moving() + staying(); }".len();
    assert_eq!(read_lo, 120);

    let sources = Sources::new("", SHARED_OFFSET_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let vfs_sym = ast.symbols().intern("vfs");
            let root = opening(fe, "main.cpp", "legacy");
            let vfs = opening(fe, "main.cpp", "vfs");
            let fid = fe.main_file.unwrap();
            let at = |o: usize| loc_in(fe, fid, u32::try_from(o).unwrap());
            let segments = [
                seg(root, None, Some(at(staying_lo)), SplitSide::Moved),
                seg(root, Some(at(staying_lo)), Some(at(vfs_rbrace)), SplitSide::Retained),
                seg(root, Some(at(vfs_rbrace)), Some(at(120)), SplitSide::Moved),
                seg(root, Some(at(120)), Some(at(read_hi)), SplitSide::Retained),
                seg(root, Some(at(read_hi)), None, SplitSide::Moved),
                seg(vfs, None, Some(at(staying_lo)), SplitSide::Moved),
                seg(vfs, Some(at(staying_lo)), Some(at(vfs_rbrace)), SplitSide::Retained),
                seg(vfs, Some(at(vfs_rbrace)), None, SplitSide::Moved),
            ];
            let target = [mason, vfs_sym];
            let mk = |pos: Loc, at_boundary| AddedUsingDirective {
                at: pos,
                written: &target,
                rooted: true,
                target: &target,
                guard: false,
                at_boundary,
            };
            let tu = NsRef::Real(ast.tu);
            let moving_other = expr_at(
                fe,
                SHARED_OFFSET_SRC,
                "other() { return moving()",
                "other() { return ".len(),
            );
            let staying_other = expr_at(
                fe,
                SHARED_OFFSET_SRC,
                "other() { return moving() + staying()",
                "other() { return moving() + ".len(),
            );
            let moving_read = expr_at(
                fe,
                SHARED_OFFSET_SRC,
                "read() { return moving()",
                "read() { return ".len(),
            );
            let build = |side| {
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, vfs],
                    &segments,
                    mason,
                    &[mk(at(120), Some(side))],
                )
                .unwrap()
            };

            let ends = build(BoundarySide::EndsSegment);
            assert_eq!(respell_admissible(&ends, moving_other, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&ends, staying_other, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&ends, moving_read, 0, tu, false),
                Err(R::QualifierUnstable)
            );

            let starts = build(BoundarySide::StartsSegment);
            assert_eq!(
                respell_admissible(&starts, moving_other, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(respell_admissible(&starts, moving_read, 0, tu, false), Ok(vec![]));

            assert_shared_offset_refusals(fe, SHARED_OFFSET_SRC, (root, vfs), &segments, &mk);
            assert_shared_offset_oracles(&sources, compat);
        });
    }
}

fn assert_shared_offset_oracles(sources: &Sources, compat: &str) {
    let post_ends = "\
namespace mason { namespace vfs { int moving() { return 0; } } }
namespace legacy { namespace vfs { int staying() { return 0; } } }
namespace mason { namespace vfs {} using namespace legacy::vfs; using namespace ::mason::vfs; }
namespace legacy { int read() { return ::mason::vfs::moving() + ::legacy::vfs::staying(); } }
namespace mason { int other() { return moving() + staying(); } }
int main() { return legacy::read() + mason::other(); }
";
    clang(sources, compat, post_ends, None);
    let post_starts = post_ends.replace(
        "using namespace ::mason::vfs; }\nnamespace legacy { ",
        "}\nnamespace legacy { using namespace ::mason::vfs; ",
    );
    clang(sources, compat, &post_starts, Some("undeclared identifier 'moving'"));
}

fn assert_shared_offset_refusals<'a>(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    (root, vfs): (DeclId, DeclId),
    segments: &[OpeningWrapSegment],
    mk: &impl Fn(Loc, Option<BoundarySide>) -> AddedUsingDirective<'a>,
) {
    let ast = fe.ast;
    let mason = ast.symbols().intern("mason");
    let fid = fe.main_file.unwrap();
    let at = |o: usize| loc_in(fe, fid, u32::try_from(o).unwrap());
    let missing = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[root, vfs],
        segments,
        mason,
        &[mk(at(120), None)],
    )
    .unwrap_err();
    assert_eq!(
        missing,
        SplitSegmentRefusal {
            segment: Some(2),
            opening: Some(root),
            boundary: Some(at(120)),
            decl: None,
            reason: R::DirectiveSite,
        }
    );
    let other_lo = src.find("int other()").unwrap();
    for side in [BoundarySide::EndsSegment, BoundarySide::StartsSegment] {
        let non_boundary = RequalSession::with_split_segments(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[root, vfs],
            segments,
            mason,
            &[mk(at(other_lo), Some(side))],
        )
        .unwrap_err();
        assert_eq!(
            non_boundary,
            SplitSegmentRefusal {
                segment: Some(4),
                opening: Some(root),
                boundary: Some(at(other_lo)),
                decl: None,
                reason: R::DirectiveSite,
            }
        );
    }
    let main_lo = src.find("int main()").unwrap();
    let tu_non_boundary = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[root, vfs],
        segments,
        mason,
        &[mk(at(main_lo), Some(BoundarySide::StartsSegment))],
    )
    .unwrap_err();
    assert_eq!(tu_non_boundary.reason, R::DirectiveSite);
    assert_eq!(tu_non_boundary.boundary, Some(at(main_lo)));
}

const MEMBER_FORMS_SRC: &str = "\
struct Local { int n; };
namespace legacy {
namespace route {
int moving_fn() { return 1; }
struct Adapter {
  int n;
  Adapter(Local p, int q);
  Local fetch();
};
}
}
using namespace legacy;
route::Adapter::Adapter(Local p, int q) : n(p.n + q) {}
Local route::Adapter::fetch() { return {n}; }
";

#[test]
fn retained_segment_out_of_line_member_and_constructor_forms() {
    let sources = Sources::new("", MEMBER_FORMS_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let route = opening(fe, "main.cpp", "route");
            let fid = fe.main_file.unwrap();
            let cut = find_loc(fe, fid, MEMBER_FORMS_SRC, "struct Adapter");
            let end_off =
                MEMBER_FORMS_SRC.find("Local fetch();\n};").unwrap() + "Local fetch();\n};".len();
            let end_adapter = loc_in(fe, fid, u32::try_from(end_off).unwrap());
            let segments = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), Some(end_adapter), SplitSide::Retained),
                seg(root, Some(end_adapter), None, SplitSide::Moved),
                seg(route, None, Some(cut), SplitSide::Moved),
                seg(route, Some(cut), Some(end_adapter), SplitSide::Retained),
                seg(route, Some(end_adapter), None, SplitSide::Moved),
            ];
            let added = AddedUsingDirective {
                at: find_loc(fe, fid, MEMBER_FORMS_SRC, "route::Adapter::Adapter"),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, route],
                &segments,
                mason,
                &[added],
            )
            .unwrap();
            let tu = NsRef::Real(ast.tu);
            let old_legacy = NsRef::Real(ast.primary_context(root));

            let ctor = row(fe, MEMBER_FORMS_SRC, "route::Adapter::Adapter");
            assert_eq!(
                respell_member_declarator_admissible(&session, ctor, 0, tu, Unrooted),
                Err(R::QualifierUnstable)
            );
            let ctor_edit =
                respell_member_declarator_admissible(&session, ctor, 0, old_legacy, Unrooted)
                    .unwrap();
            assert_eq!(ctor_edit.namespace_prefix, [legacy]);

            let fetch = row(fe, MEMBER_FORMS_SRC, "route::Adapter::fetch");
            assert_eq!(
                respell_member_declarator_admissible(&session, fetch, 0, tu, Unrooted),
                Err(R::QualifierUnstable)
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let edit =
                    respell_member_declarator_admissible(&session, fetch, 0, old_legacy, form)
                        .unwrap_or_else(|e| panic!("c{compat}, {form:?}: {e:?}"));
                assert_eq!(edit.namespace_prefix, [legacy]);
                assert_eq!(edit.trailing_return.is_some(), form == TrailingReturn);
            }
            assert_member_forms_oracles(&sources, compat);
        });
    }
}

fn assert_member_forms_oracles(sources: &Sources, compat: &str) {
    let base_post = "\
struct Local { int n; };
namespace mason { namespace route { int moving_fn() { return 1; } } }
namespace legacy { namespace route {
struct Adapter { int n; Adapter(Local p, int q); Local fetch(); };
} }
namespace mason { namespace route {} }
using namespace legacy;
using namespace ::mason;
legacy::route::Adapter::Adapter(Local p, int q) : n(p.n + q) {}
FETCH
int main() {
  legacy::route::Adapter a({4}, 6);
  return !(a.fetch().n == 10 && mason::route::moving_fn() == 1);
}
";
    for fetch_def in [
        "Local legacy::route::Adapter::fetch() { return {n}; }",
        "Local (::legacy::route::Adapter::fetch)() { return {n}; }",
        "auto ::legacy::route::Adapter::fetch() -> Local { return {n}; }",
    ] {
        clang(sources, compat, &base_post.replace("FETCH", fetch_def), None);
    }
}

#[test]
fn segment_boundary_before_vs_after_query_site_visibility() {
    const SRC: &str = "\
namespace legacy {
int first_decl() { return 1; }
int second_decl() { return 2; }
int third_decl() { return 3; }
}
int main() { return 0; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let fid = fe.main_file.unwrap();
            let cut = find_loc(fe, fid, SRC, "int second_decl");
            let before_cut = find_loc(fe, fid, SRC, "int first_decl");
            let after_cut = find_loc(fe, fid, SRC, "int third_decl");

            for (first_side, second_side, reopened_ns) in [
                (SplitSide::Moved, SplitSide::Retained, legacy),
                (SplitSide::Retained, SplitSide::Moved, mason),
            ] {
                let segs = [
                    seg(root, None, Some(cut), first_side),
                    seg(root, Some(cut), None, second_side),
                ];
                let path = [reopened_ns];
                let dir = |at, at_boundary| AddedUsingDirective {
                    at,
                    written: &path,
                    rooted: true,
                    target: &path,
                    guard: false,
                    at_boundary,
                };
                for (at, boundary) in [(before_cut, None), (cut, Some(BoundarySide::EndsSegment))] {
                    assert_eq!(
                        RequalSession::with_split_segments(
                            ast,
                            fe.sm,
                            fe.pp.record().unwrap(),
                            &[root],
                            &segs,
                            mason,
                            &[dir(at, boundary)],
                        )
                        .unwrap()
                        .added_directive_nomination(0),
                        Err(R::DirectiveNomination)
                    );
                }
                for (at, boundary) in [(cut, Some(BoundarySide::StartsSegment)), (after_cut, None)]
                {
                    RequalSession::with_split_segments(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &[root],
                        &segs,
                        mason,
                        &[dir(at, boundary)],
                    )
                    .unwrap()
                    .added_directive_nomination(0)
                    .unwrap();
                }
            }
        });
    }
}

#[test]
fn cpp17_nested_namespace_definition_split_in_place() {
    const SRC: &str = "\
template<class T> struct Box { T value; };
namespace legacy::vfs {
int moving() { return 0; }
Box<int> f();
}
using namespace legacy;
Box<int> vfs::f() { return {7}; }
int main() { return vfs::f().value - 7; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let vfs = opening(fe, "main.cpp", "vfs");
            let fid = fe.main_file.unwrap();
            let cut = find_loc(fe, fid, SRC, "Box<int> f();");
            let added = AddedUsingDirective {
                at: find_loc(fe, fid, SRC, "Box<int> vfs::f()"),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let tu = NsRef::Real(ast.tu);
            let old_legacy = NsRef::Real(ast.primary_context(root));
            let f = redecl_at_first(fe, SRC, "Box<int> vfs::f()", "Box<int> vfs::".len());

            let vfs_only = [
                seg(vfs, None, Some(cut), SplitSide::Moved),
                seg(vfs, Some(cut), None, SplitSide::Retained),
            ];
            let root_only = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
            ];
            let both = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(vfs, None, Some(cut), SplitSide::Moved),
                seg(vfs, Some(cut), None, SplitSide::Retained),
            ];
            for (label, edited, segments) in [
                ("vfs-only", [vfs].as_slice(), vfs_only.as_slice()),
                ("root-only", [root].as_slice(), root_only.as_slice()),
                ("both", [root, vfs].as_slice(), both.as_slice()),
            ] {
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    edited,
                    segments,
                    mason,
                    &[added],
                )
                .unwrap_or_else(|e| panic!("c{compat}, {label}: {e:?}"));
                assert_eq!(
                    respell_admissible(&session, f, 0, tu, false),
                    Err(R::QualifierUnstable)
                );
                assert_eq!(respell_admissible(&session, f, 0, old_legacy, false), Ok(vec![legacy]));
            }

            let mismatched = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(vfs, None, Some(cut), SplitSide::Retained),
                seg(vfs, Some(cut), None, SplitSide::Moved),
            ];
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, vfs],
                &mismatched,
                mason,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
            assert_eq!(err.opening, Some(vfs));

            let post = "\
template<class T> struct Box { T value; };
namespace mason::vfs { int moving() { return 0; } }
namespace legacy::vfs { Box<int> f(); }
using namespace legacy;
using namespace ::mason;
Box<int> legacy::vfs::f() { return {7}; }
int main() { return legacy::vfs::f().value - 7 + mason::vfs::moving(); }
";
            clang(&sources, compat, post, None);
        });
    }
}

#[test]
fn unnamed_namespace_split_across_segments() {
    const SRC: &str = "\
struct T { int n; };
namespace legacy {
namespace {
namespace sys { int z; }
struct Impl { void run(); int n = 0; };
}
void Impl::run() { n = 1; }
int check() { Impl i; i.run(); return i.n - 1; }
}
namespace sys { T g(); }
T sys::g() { return {1}; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let anon =
                ast.namespace_defs().find(|n| n.parent == root && n.name.is_none()).unwrap().decl;
            let fid = fe.main_file.unwrap();
            let cut = find_loc(fe, fid, SRC, "struct Impl");
            let segments = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(anon, None, Some(cut), SplitSide::Moved),
                seg(anon, Some(cut), None, SplitSide::Retained),
            ];
            let added = AddedUsingDirective {
                at: find_loc(fe, fid, SRC, "T sys::g()"),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, anon],
                &segments,
                mason,
                &[added],
            )
            .unwrap();
            let tu = NsRef::Real(ast.tu);

            let g = row(fe, SRC, "sys::g");
            assert_eq!(respell_admissible(&session, g, 0, tu, false), Err(R::QualifierUnstable));

            let run = row(fe, SRC, "Impl::run");
            assert_eq!(respell_admissible(&session, run, 0, tu, false), Ok(vec![]));
            let edit =
                respell_member_declarator_admissible(&session, run, 0, tu, Unrooted).unwrap();
            assert!(edit.namespace_prefix.is_empty());

            let post_ok = "\
struct T { int n; };
namespace mason { namespace { namespace sys { int z; } } }
namespace legacy {
namespace { struct Impl { void run(); int n = 0; }; }
void Impl::run() { n = 1; }
int check() { Impl i; i.run(); return i.n - 1; }
}
namespace sys { T g(); }
using namespace ::mason;
T (::sys::g)() { return {1}; }
int main() { return legacy::check() + (::sys::g().n - 1); }
";
            clang(&sources, compat, post_ok, None);
            clang(
                &sources,
                compat,
                &post_ok.replace("T (::sys::g)()", "T sys::g()"),
                Some("ambiguous"),
            );
        });
    }
}

const REFUSAL_HEADER: &str = "namespace extra { int ext_decl; }\n";
const REFUSAL_SRC: &str = "\
#include \"lookup.h\"
#define PAIR int m1(); int m2();
namespace legacy {
int stays() { return 0; }
PAIR
extern \"C\" {
int c1();
int c2();
}
namespace vfs {
int a();
int b();
}
#define mason bad_mason
int after_macro();
#undef mason
}
";

#[test]
fn split_segment_refusal_payloads_for_cuts_macros_and_linkage() {
    let sources = Sources::new(REFUSAL_HEADER, REFUSAL_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let fid = fe.main_file.unwrap();
            let at = |offset: usize| loc_in(fe, fid, u32::try_from(offset).unwrap());
            let run = |segs: &[OpeningWrapSegment]| {
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    segs,
                    mason,
                    &[],
                )
                .unwrap_err()
            };

            let mid_stays = at(REFUSAL_SRC.find("return 0;").unwrap());
            let stays_decl = ast
                .members(root)
                .find(|&d| {
                    ast.decls.get(d).name() == DeclName::ident(ast.symbols().intern("stays"))
                })
                .unwrap();
            assert_eq!(
                run(&[
                    seg(root, None, Some(mid_stays), SplitSide::Moved),
                    seg(root, Some(mid_stays), None, SplitSide::Retained)
                ]),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(mid_stays),
                    decl: Some(stays_decl),
                    reason: R::UnsupportedForm
                }
            );

            let mid_macro = at(REFUSAL_SRC.find("\nPAIR\n").unwrap() + 3);
            assert_eq!(
                run(&[
                    seg(root, None, Some(mid_macro), SplitSide::Moved),
                    seg(root, Some(mid_macro), None, SplitSide::Retained)
                ]),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(mid_macro),
                    decl: None,
                    reason: R::InsideMacroInvocation
                }
            );

            let in_extern = find_loc(fe, fid, REFUSAL_SRC, "int c2();");
            let linkage_decl = ast
                .members(root)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::LinkageSpec)
                .unwrap();
            assert_eq!(
                run(&[
                    seg(root, None, Some(in_extern), SplitSide::Moved),
                    seg(root, Some(in_extern), None, SplitSide::Retained)
                ]),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(in_extern),
                    decl: Some(linkage_decl),
                    reason: R::UnsupportedForm
                }
            );

            let at_macro_cut = find_loc(fe, fid, REFUSAL_SRC, "int after_macro();");
            assert_eq!(
                run(&[
                    seg(root, None, Some(at_macro_cut), SplitSide::Retained),
                    seg(root, Some(at_macro_cut), None, SplitSide::Moved)
                ]),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(at_macro_cut),
                    decl: None,
                    reason: R::QualifierIsMacro(mason)
                }
            );
        });
    }
}

#[test]
fn split_segment_refusal_payloads_for_nesting_and_files() {
    let sources = Sources::new(REFUSAL_HEADER, REFUSAL_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let vfs = opening(fe, "main.cpp", "vfs");
            let fid = fe.main_file.unwrap();
            let mid_vfs = find_loc(fe, fid, REFUSAL_SRC, "int b();");
            let run = |edited: &[DeclId], segs: &[OpeningWrapSegment]| {
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    edited,
                    segs,
                    mason,
                    &[],
                )
                .unwrap_err()
            };

            assert_eq!(
                run(
                    &[root],
                    &[
                        seg(root, None, Some(mid_vfs), SplitSide::Moved),
                        seg(root, Some(mid_vfs), None, SplitSide::Retained),
                    ]
                ),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(mid_vfs),
                    decl: Some(vfs),
                    reason: R::UnsupportedForm
                }
            );
            assert_eq!(
                run(
                    &[root, vfs],
                    &[
                        seg(root, None, None, SplitSide::Retained),
                        seg(vfs, None, Some(mid_vfs), SplitSide::Moved),
                        seg(vfs, Some(mid_vfs), None, SplitSide::Retained),
                    ]
                ),
                SplitSegmentRefusal {
                    segment: Some(1),
                    opening: Some(vfs),
                    boundary: Some(ast.namespace_def(vfs).unwrap().namespace_kw),
                    decl: Some(vfs),
                    reason: R::UnsupportedForm
                }
            );
            assert_eq!(
                run(
                    &[root, vfs],
                    &[
                        seg(root, None, None, SplitSide::Moved),
                        seg(vfs, None, Some(mid_vfs), SplitSide::Moved),
                        seg(vfs, Some(mid_vfs), None, SplitSide::Retained),
                    ]
                ),
                SplitSegmentRefusal {
                    segment: Some(2),
                    opening: Some(vfs),
                    boundary: Some(mid_vfs),
                    decl: Some(vfs),
                    reason: R::UnsupportedForm
                }
            );

            let other_file_loc =
                find_loc(fe, file_id(fe, "lookup.h"), REFUSAL_HEADER, "int ext_decl;");
            assert_eq!(
                run(
                    &[root],
                    &[
                        seg(root, None, Some(other_file_loc), SplitSide::Moved),
                        seg(root, Some(other_file_loc), None, SplitSide::Retained),
                    ]
                ),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(other_file_loc),
                    decl: None,
                    reason: R::UnsupportedForm
                }
            );
        });
    }
}

#[test]
fn split_segment_refusal_for_export_block() {
    const MOD_SRC: &str = "\
export module m;
namespace legacy {
export {
int e1();
int e2();
}
}
";
    let mod_sources = Sources::new("", MOD_SRC);
    for compat in ["19", "22"] {
        mod_sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let in_export = find_loc(fe, fe.main_file.unwrap(), MOD_SRC, "int e2();");
            let export_decl =
                ast.members(root).find(|&d| ast.decls.get(d).kind() == DeclKind::Export).unwrap();
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(in_export), SplitSide::Moved),
                    seg(root, Some(in_export), None, SplitSide::Retained),
                ],
                mason,
                &[],
            )
            .unwrap_err();
            assert_eq!(
                err,
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(root),
                    boundary: Some(in_export),
                    decl: Some(export_decl),
                    reason: R::UnsupportedForm
                }
            );
        });
    }
}

#[test]
fn split_segment_refusal_for_split_redeclaration() {
    const REDECL_SRC: &str = "\
namespace legacy {
int dup();
int dup();
}
int legacy::dup() { return 1; }
";
    let redecl_sources = Sources::new("", REDECL_SRC);
    for compat in ["19", "22"] {
        redecl_sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let dup = ast.symbols().intern("dup");
            let root = opening(fe, "main.cpp", "legacy");
            let fid = fe.main_file.unwrap();
            let second_dup =
                loc_in(fe, fid, u32::try_from(REDECL_SRC.rfind("int dup();").unwrap()).unwrap());
            let segments = [
                seg(root, None, Some(second_dup), SplitSide::Moved),
                seg(root, Some(second_dup), None, SplitSide::Retained),
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &segments,
                mason,
                &[],
            )
            .unwrap();
            let def = row(fe, REDECL_SRC, "legacy::dup");
            assert_eq!(
                respell_admissible(&session, def, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable)
            );

            let lowered = [
                SplitSegment {
                    opening: root,
                    start: None,
                    end: Some(second_dup),
                    side: SplitSide::Moved,
                },
                SplitSegment {
                    opening: root,
                    start: Some(second_dup),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let lookup =
                NamespaceLookupAt::with_split_segments(ast, fe.sm, &lowered, mason, &[]).unwrap();
            let at_def = find_loc(fe, fid, REDECL_SRC, "int legacy::dup");
            let res = lookup.lookup(
                at_def,
                ast.tu,
                &[legacy],
                false,
                DeclName::ident(dup),
                LookupKind::Ordinary,
            );
            assert!(
                matches!(res, Err(NsViewError::SplitRedeclaration(_))),
                "c{compat}: expected SplitRedeclaration, got {res:?}"
            );
        });
    }
}

fn assert_whole_rename_ok(fe: &FrontEnd<'_, '_>, root: DeclId) {
    let mason = fe.ast.symbols().intern("mason");
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[root],
        &[seg(root, None, None, SplitSide::Moved)],
        mason,
        &[],
    )
    .unwrap();
    RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[root],
        mason,
        &[],
    )
    .unwrap();
}

#[test]
fn split_segment_inline_reopen_chain_certifies_and_top_level_inline_refuses() {
    const SRC: &str = "\
namespace legacy {
inline namespace v1 {
int a();
int b();
namespace inner { int x(); int y(); }
}
namespace v1 {
int c();
int d();
}
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let v1_sym = ast.symbols().intern("v1");
            let root = opening(fe, "main.cpp", "legacy");
            let v1_openings: Vec<_> = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(v1_sym))
                .map(|n| n.decl)
                .collect();
            assert_eq!(v1_openings.len(), 2);
            let (v1_inline, v1_reopen) = (v1_openings[0], v1_openings[1]);
            let inner = opening(fe, "main.cpp", "inner");
            let fid = fe.main_file.unwrap();
            let run = |edited: &[DeclId], segs: &[OpeningWrapSegment]| {
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    edited,
                    segs,
                    mason,
                    &[],
                )
                .unwrap()
            };

            let direct_cut = find_loc(fe, fid, SRC, "int b();");
            let s1 = run(
                &[root, v1_inline],
                &[
                    seg(root, None, Some(direct_cut), SplitSide::Moved),
                    seg(root, Some(direct_cut), None, SplitSide::Retained),
                    seg(v1_inline, None, Some(direct_cut), SplitSide::Moved),
                    seg(v1_inline, Some(direct_cut), None, SplitSide::Retained),
                ],
            );
            let c1 = s1.split_reopen_chain(direct_cut).unwrap();
            assert_eq!(c1.close_braces, 2);
            assert_eq!(c1.render(ast.symbols()), "} }\nnamespace legacy { inline namespace v1 {");

            let nested_cut = find_loc(fe, fid, SRC, "int y();");
            let s2 = run(
                &[root, v1_inline, inner],
                &[
                    seg(root, None, Some(nested_cut), SplitSide::Moved),
                    seg(root, Some(nested_cut), None, SplitSide::Retained),
                    seg(v1_inline, None, Some(nested_cut), SplitSide::Moved),
                    seg(v1_inline, Some(nested_cut), None, SplitSide::Retained),
                    seg(inner, None, Some(nested_cut), SplitSide::Moved),
                    seg(inner, Some(nested_cut), None, SplitSide::Retained),
                ],
            );
            let c2 = s2.split_reopen_chain(nested_cut).unwrap();
            assert_eq!(c2.close_braces, 3);
            assert_eq!(
                c2.render(ast.symbols()),
                "} } }\nnamespace legacy { inline namespace v1 { namespace inner {"
            );

            let reopen_cut = find_loc(fe, fid, SRC, "int d();");
            let s3 = run(
                &[root, v1_reopen],
                &[
                    seg(root, None, Some(reopen_cut), SplitSide::Moved),
                    seg(root, Some(reopen_cut), None, SplitSide::Retained),
                    seg(v1_reopen, None, Some(reopen_cut), SplitSide::Moved),
                    seg(v1_reopen, Some(reopen_cut), None, SplitSide::Retained),
                ],
            );
            let c3 = s3.split_reopen_chain(reopen_cut).unwrap();
            assert_eq!(c3.close_braces, 2);
            assert_eq!(c3.render(ast.symbols()), "} }\nnamespace legacy { inline namespace v1 {");

            // Control: whole-opening rename without cuts still accepts inline namespaces.
            assert_whole_rename_ok(fe, root);
        });
    }
}

#[test]
fn split_segment_top_level_inline_root_remains_refused() {
    const TOP_INLINE_SRC: &str = "inline namespace legacy {\nint a();\nint b();\n}\n";
    let top_sources = Sources::new("", TOP_INLINE_SRC);
    for compat in ["19", "22"] {
        top_sources.check(compat, |fe| {
            let root = opening(fe, "main.cpp", "legacy");
            let cut = find_loc(fe, fe.main_file.unwrap(), TOP_INLINE_SRC, "int b();");
            let err = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                fe.ast.symbols().intern("mason"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
        });
    }
}

#[test]
fn split_segment_attributed_reopen_chain_certifies_allowlisted_and_refuses_unknown() {
    const DEPRECATED_SRC: &str = "namespace [[deprecated]] legacy {\nint a();\nint b();\n}\n";
    const VISIBILITY_SRC: &str = "namespace legacy {\nnamespace __attribute__((visibility(\"hidden\"))) vfs {\nint a();\nint b();\n}\n}\n";
    const ANCESTOR_ATTR_SRC: &str =
        "namespace [[deprecated]] legacy {\nnamespace vfs::sub {\nint a();\nint b();\n}\n}\n";
    const UNKNOWN_ATTR_SRC: &str = "namespace [[maybe_unused]] legacy {\nint a();\nint b();\n}\n";
    const ANNOTATE_ATTR_SRC: &str = "namespace legacy {\nnamespace __attribute__((annotate(\"custom\"))) vfs {\nint a();\nint b();\n}\n}\n";

    let check_certified = |src: &str, nested: Option<&str>, expected_render: &str| {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let mason = ast.symbols().intern("mason");
                let root = opening(fe, "main.cpp", "legacy");
                let cut = find_loc(fe, fe.main_file.unwrap(), src, "int b();");
                let mut edited = vec![root];
                let mut segs = vec![
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ];
                if let Some(child_name) = nested {
                    let child = opening(fe, "main.cpp", child_name);
                    edited.push(child);
                    segs.push(seg(child, None, Some(cut), SplitSide::Moved));
                    segs.push(seg(child, Some(cut), None, SplitSide::Retained));
                }
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &edited,
                    &segs,
                    mason,
                    &[],
                )
                .unwrap();
                let chain = session.split_reopen_chain(cut).unwrap();
                assert_eq!(chain.render(ast.symbols()), expected_render, "c{compat}");
                assert_whole_rename_ok(fe, root);
            });
        }
    };

    check_certified(DEPRECATED_SRC, None, "}\nnamespace [[deprecated]] legacy {");
    check_certified(
        VISIBILITY_SRC,
        Some("vfs"),
        "} }\nnamespace legacy { namespace __attribute__((visibility(\"hidden\"))) vfs {",
    );
    check_certified(
        ANCESTOR_ATTR_SRC,
        Some("sub"),
        "} }\nnamespace [[deprecated]] legacy { namespace vfs::sub {",
    );

    let check_refusal = |src: &str, nested: Option<&str>, offending_name: &str| {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let mason = ast.symbols().intern("mason");
                let root = opening(fe, "main.cpp", "legacy");
                let offending = opening(fe, "main.cpp", offending_name);
                let cut = find_loc(fe, fe.main_file.unwrap(), src, "int b();");
                let mut edited = vec![root];
                let mut segs = vec![
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ];
                if let Some(child_name) = nested {
                    let child = opening(fe, "main.cpp", child_name);
                    edited.push(child);
                    segs.push(seg(child, None, Some(cut), SplitSide::Moved));
                    segs.push(seg(child, Some(cut), None, SplitSide::Retained));
                }
                let err = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &edited,
                    &segs,
                    mason,
                    &[],
                )
                .unwrap_err();
                assert_eq!(
                    err,
                    SplitSegmentRefusal {
                        segment: Some(0),
                        opening: Some(offending),
                        boundary: Some(cut),
                        decl: Some(offending),
                        reason: R::UnsupportedForm,
                    }
                );
                assert_whole_rename_ok(fe, root);
            });
        }
    };

    check_refusal(UNKNOWN_ATTR_SRC, None, "legacy");
    check_refusal(ANNOTATE_ATTR_SRC, Some("vfs"), "vfs");
}

#[test]
fn split_segment_refusal_names_enclosing_linkage_or_export_for_nested_namespaces() {
    const OUTER_LINKAGE_SRC: &str =
        "extern \"C++\" {\nnamespace legacy {\nint a();\nint b();\n}\n}\n";
    const INNER_LINKAGE_SRC: &str =
        "namespace legacy {\nextern \"C++\" {\nnamespace vfs {\nint a();\nint b();\n}\n}\n}\n";
    const OUTER_EXPORT_SRC: &str =
        "export module m;\nexport {\nnamespace legacy {\nint a();\nint b();\n}\n}\n";

    for (src, kind) in
        [(OUTER_LINKAGE_SRC, DeclKind::LinkageSpec), (OUTER_EXPORT_SRC, DeclKind::Export)]
    {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let mason = ast.symbols().intern("mason");
                let root = opening(fe, "main.cpp", "legacy");
                let wrapper =
                    ast.members(ast.tu).find(|&d| ast.decls.get(d).kind() == kind).unwrap();
                let cut = find_loc(fe, fe.main_file.unwrap(), src, "int b();");
                assert_eq!(
                    RequalSession::with_split_segments(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &[root],
                        &[
                            seg(root, None, Some(cut), SplitSide::Moved),
                            seg(root, Some(cut), None, SplitSide::Retained),
                        ],
                        mason,
                        &[],
                    )
                    .unwrap_err(),
                    SplitSegmentRefusal {
                        segment: Some(0),
                        opening: Some(root),
                        boundary: Some(cut),
                        decl: Some(wrapper),
                        reason: R::UnsupportedForm,
                    }
                );
            });
        }
    }

    let inner_sources = Sources::new("", INNER_LINKAGE_SRC);
    for compat in ["19", "22"] {
        inner_sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let vfs = opening(fe, "main.cpp", "vfs");
            let linkage = ast
                .members(root)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::LinkageSpec)
                .unwrap();
            let cut = find_loc(fe, fe.main_file.unwrap(), INNER_LINKAGE_SRC, "int b();");
            for (edited, segs, expected_op) in [
                (
                    vec![root],
                    vec![
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                    ],
                    root,
                ),
                (
                    vec![root, vfs],
                    vec![
                        seg(vfs, None, Some(cut), SplitSide::Moved),
                        seg(vfs, Some(cut), None, SplitSide::Retained),
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                    ],
                    vfs,
                ),
            ] {
                assert_eq!(
                    RequalSession::with_split_segments(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &edited,
                        &segs,
                        mason,
                        &[],
                    )
                    .unwrap_err(),
                    SplitSegmentRefusal {
                        segment: Some(0),
                        opening: Some(expected_op),
                        boundary: Some(cut),
                        decl: Some(linkage),
                        reason: R::UnsupportedForm,
                    }
                );
            }
        });
    }
}

#[test]
fn nothing_moved_and_same_side_cuts_are_accepted() {
    const SRC: &str = "\
namespace legacy {
int first() { return 1; }
int second() { return 2; }
}
int main() { return legacy::first() + legacy::second() - 3; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let root = opening(fe, "main.cpp", "legacy");
            let cut = find_loc(fe, fe.main_file.unwrap(), SRC, "int second()");
            let tu = NsRef::Real(ast.tu);
            let first_ref = expr_at(fe, SRC, "legacy::first()", "legacy::".len());

            // Whole opening retained (nothing moved).
            let none_moved = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[seg(root, None, None, SplitSide::Retained)],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(respell_admissible(&none_moved, first_ref, 0, tu, false), Ok(vec![]));

            // Same-side cuts (Retained -> Retained and Moved -> Moved).
            for side in [SplitSide::Retained, SplitSide::Moved] {
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &[seg(root, None, Some(cut), side), seg(root, Some(cut), None, side)],
                    mason,
                    &[],
                )
                .unwrap();
            }
        });
    }
}

/// WP-4731 + WP-4710: split sessions certify all five positive C-language-
/// linkage repros as `"unchanged: C language linkage"`, allow splitting an
/// all-C-linkage entity across `Moved` (`acme`) and `Retained` (`legacy`)
/// segments without `SplitRedeclaration`, and pass `clang++-19` & `clang++-22`
/// compile+run oracles.
#[test]
fn split_segments_certifies_unchanged_c_language_linkage_repros() {
    let cases = [
        (
            "anon-fn",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             namespace { extern \"C\" int c_fn(int x) { return x; } }\n\
             int main() { return legacy::c_fn(7) == 7 ? 0 : 1; }\n",
            "int c_fn(int x) { return x; }",
            "int ".len(),
            true,
        ),
        (
            "nested-c",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             extern \"C\" { extern \"C\" { int c_fn(int x) { return x; } } }\n\
             int main() { return legacy::c_fn(7) == 7 ? 0 : 1; }\n",
            "int c_fn(int x) { return x; }",
            "int ".len(),
            false,
        ),
        (
            "cxx-then-c",
            "namespace legacy { extern \"C\" int c_fn(int); }\n\
             extern \"C++\" { extern \"C\" int c_fn(int) { return 0; } }\n\
             int main() { return legacy::c_fn(7); }\n",
            "int c_fn(int) { return 0; }",
            "int ".len(),
            true,
        ),
        (
            "file-hook",
            "namespace legacy { extern \"C\" int c_hook(); }\n\
             extern \"C\" int c_hook() { return 0; }\n\
             int main() { return legacy::c_hook(); }\n",
            "int c_hook() { return 0; }",
            "int ".len(),
            true,
        ),
        (
            "braced-var",
            "namespace legacy { extern \"C\" { extern int c_var; } }\n\
             extern \"C\" { int c_var = 1; }\n\
             int main() { return legacy::c_var == 1 ? 0 : 1; }\n",
            "int c_var = 1;",
            "int ".len(),
            false,
        ),
    ];

    for (label, source, needle, name_offset, expected_braceless) in cases {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let root = opening(fe, "main.cpp", "legacy");
                let tu = NsRef::Real(ast.tu);
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &[seg(root, None, None, SplitSide::Moved)],
                    acme,
                    &[],
                )
                .unwrap_or_else(|e| panic!("{label} c{compat}: {e:?}"));
                let id = redecl_at_first(fe, source, needle, name_offset);
                let kept_decl = ast.written_refs.declared(id).unwrap();
                let rec = session.language_linkage_record(kept_decl);
                assert_eq!(rec.linkage, LanguageLinkage::C, "{label}");
                assert_eq!(rec.lexical_spec, Some(LinkageLang::C), "{label}");
                assert!(rec.linkage_spec.is_some(), "{label}");
                assert_eq!(rec.braceless, expected_braceless, "{label}");
                assert!(rec.all_redecls_c_linkage, "{label}");

                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    let edit = respell_namespace_declarator_admissible(
                        &session,
                        id,
                        0,
                        NsRef::New(0),
                        form,
                    )
                    .unwrap_or_else(|e| panic!("{label} c{compat} {form:?}: {e:?}"));
                    assert!(edit.is_unchanged(), "{label} {form:?}");
                    assert!(edit.namespace_prefix.is_empty(), "{label} {form:?}");
                    assert_eq!(edit.trailing_return, None, "{label} {form:?}");
                    let cert = edit.unchanged.expect("typed unchanged certificate");
                    assert_eq!(cert, UnchangedDeclarator::CLanguageLinkage(rec));
                    assert_eq!(cert.label(), "unchanged: C language linkage");
                }
                assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]), "{label}");
            });
            let post = source
                .replacen("namespace legacy", "namespace acme", 1)
                .replace("legacy::", "acme::");
            clang(&sources, compat, &post, None);
        }
    }
}

/// WP-4731 + WP-4710: splitting one physical opening of `legacy` into a Moved
/// (`acme`) segment and a Retained (`legacy`) segment where both segments
/// declare the same `extern "C"` function must NOT trigger
/// `SplitRedeclaration`, and must certify both the retained declaration and
/// file-scope definition unchanged.
#[test]
fn split_segments_allows_splitting_all_c_linkage_entity_across_sides() {
    const SPLIT_C: &str = "\
namespace legacy {
extern \"C\" int c_fn(int x);
extern \"C\" int c_fn(int x);
}
extern \"C\" int c_fn(int x) { return x; }
int main() { return (legacy::c_fn(3) + legacy::c_fn(4) == 7) ? 0 : 1; }
";
    let sources = Sources::new("", SPLIT_C);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = opening(fe, "main.cpp", "legacy");
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(SPLIT_C.rfind("extern \"C\" int c_fn(int x);").unwrap()).unwrap(),
            );
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let retained_offset =
                SPLIT_C.rfind("extern \"C\" int c_fn(int x);").unwrap() + "extern \"C\" int ".len();
            let retained_loc =
                fe.sm.loc(fe.main_file.unwrap(), u32::try_from(retained_offset).unwrap());
            let retained_id = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Redecl && r.range.lo == retained_loc).then_some(id)
                })
                .unwrap();
            let def_id =
                redecl_at_first(fe, SPLIT_C, "int c_fn(int x) { return x; }", "int ".len());
            for id in [retained_id, def_id] {
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    let edit = respell_namespace_declarator_admissible(
                        &session,
                        id,
                        0,
                        NsRef::New(0),
                        form,
                    )
                    .unwrap_or_else(|e| panic!("split-c c{compat} {form:?}: {e:?}"));
                    assert!(edit.is_unchanged());
                    assert_eq!(edit.unchanged.unwrap().label(), "unchanged: C language linkage");
                }
            }
        });
        let post = "\
namespace acme {
extern \"C\" int c_fn(int x);
}
namespace legacy {
extern \"C\" int c_fn(int x);
}
extern \"C\" int c_fn(int x) { return x; }
int main() { return (acme::c_fn(3) + legacy::c_fn(4) == 7) ? 0 : 1; }
";
        clang(&sources, compat, post, None);
    }
}

/// WP-4731 + WP-4710: split sessions refuse a mixed-linkage split where an
/// `extern "C"` declaration moves while a plain redeclaration stays behind.
#[test]
fn split_segments_refuses_mixed_linkage_redecl_split() {
    const MIXED: &str = "\
namespace legacy {
extern \"C\" int c_mix(int x);
int c_mix(int x) { return x; }
}
int main() { return legacy::c_mix(0); }
";
    let sources = Sources::new("", MIXED);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = opening(fe, "main.cpp", "legacy");
            let cut = find_loc(fe, fe.main_file.unwrap(), MIXED, "int c_mix(int x) { return x; }");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let id = redecl_at_first(fe, MIXED, "int c_mix(int x) { return x; }", "int ".len());
            let decl = ast.written_refs.declared(id).unwrap();
            assert!(!session.language_linkage_record(decl).all_redecls_c_linkage);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert!(
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form)
                        .is_err(),
                    "mixed-linkage split must refuse ({form:?})"
                );
            }
        });
        let broken = "\
namespace acme {
extern \"C\" int c_mix(int x);
}
namespace legacy {
int c_mix(int x) { return x; }
}
int main() { return acme::c_mix(0); }
";
        clang(&sources, compat, broken, Some("undefined"));
    }
}

/// WP-4731 + WP-4710: an added `using namespace` directive that brings a
/// same-name C++-linkage function into scope refuses the C-linkage certificate
/// with `QualifierUnstable`.
#[test]
fn split_segments_refuses_added_directive_ambiguity_with_c_linkage() {
    const ADDED_AMBIG: &str = "\
namespace other { int c_fn(int x); }
namespace legacy { extern \"C\" int c_fn(int x); }
extern \"C\" int c_fn(int x) { return x; }
int main() { return legacy::c_fn(0); }
";
    let sources = Sources::new("", ADDED_AMBIG);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let other = ast.symbols().intern("other");
            let root = opening(fe, "main.cpp", "legacy");
            let at = find_loc(
                fe,
                fe.main_file.unwrap(),
                ADDED_AMBIG,
                "extern \"C\" int c_fn(int x) { return x; }",
            );
            let added = [AddedUsingDirective {
                at,
                written: &[other],
                rooted: true,
                target: &[other],
                guard: false,
                at_boundary: None,
            }];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[seg(root, None, None, SplitSide::Moved)],
                acme,
                &added,
            )
            .unwrap();
            let id =
                redecl_at_first(fe, ADDED_AMBIG, "int c_fn(int x) { return x; }", "int ".len());
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form),
                    Err(R::QualifierUnstable),
                    "added-directive ambiguity must refuse ({form:?})"
                );
            }
        });
        let ambig_prog = "\
namespace other { int c_fn(int x); }
namespace acme { extern \"C\" int c_fn(int x); }
using namespace ::other;
extern \"C\" int c_fn(int x) { return x; }
int main() { return c_fn(0); }
";
        clang(&sources, compat, ambig_prog, Some("ambiguous"));
    }
}

/// WP-4731 + WP-4710: splitting one physical opening of `legacy` into a `Moved`
/// (`acme`) segment and a `Retained` (`legacy`) segment across redeclarations of
/// a C-language-linkage function that carry default arguments (`[dcl.fct.default]/4`)
/// MUST refuse both the retained declaration, the file-scope definition, and
/// call sites with `QualifierUnstable`.
#[test]
fn split_segments_refuses_splitting_c_linkage_default_arg_entity() {
    const SPLIT_DEFAULTS: &str = "\
namespace legacy {
extern \"C\" int c_fn(int a, int b = 3);
extern \"C\" int c_fn(int a = 2, int b);
}
extern \"C\" int c_fn(int a, int b) { return a + b; }
int main() { return legacy::c_fn() == 5 ? 0 : 1; }
";
    let sources = Sources::new("", SPLIT_DEFAULTS);
    for compat in ["19", "22"] {
        clang(&sources, compat, SPLIT_DEFAULTS, None);
        let broken = "\
namespace acme {
extern \"C\" int c_fn(int a, int b = 3);
}
namespace legacy {
extern \"C\" int c_fn(int a = 2, int b);
}
extern \"C\" int c_fn(int a, int b) { return a + b; }
int main() { return legacy::c_fn() == 5 ? 0 : 1; }
";
        clang(&sources, compat, broken, Some("missing default argument"));

        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let root = opening(fe, "main.cpp", "legacy");
            let legacy_ns = NsRef::Real(ast.primary_context(root));
            let cut = find_loc(
                fe,
                fe.main_file.unwrap(),
                SPLIT_DEFAULTS,
                "extern \"C\" int c_fn(int a = 2, int b);",
            );
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let retained_id = redecl_at_first(
                fe,
                SPLIT_DEFAULTS,
                "extern \"C\" int c_fn(int a = 2, int b);",
                "extern \"C\" int ".len(),
            );
            let def_id = redecl_at_first(
                fe,
                SPLIT_DEFAULTS,
                "int c_fn(int a, int b) { return a + b; }",
                "int ".len(),
            );
            let call_id = expr_at(fe, SPLIT_DEFAULTS, "legacy::c_fn()", "legacy::".len());

            for id in [retained_id, def_id] {
                for target in [NsRef::New(0), legacy_ns] {
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert_eq!(
                            respell_namespace_declarator_admissible(&session, id, 0, target, form),
                            Err(R::QualifierUnstable),
                            "F4(d) split-defaults c{compat} {target:?} {form:?}"
                        );
                    }
                }
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "F4(d) split-defaults c{compat} keep-as-written"
                );
            }
            assert_eq!(
                respell_admissible(&session, call_id, 0, tu, false),
                Err(R::QualifierUnstable),
                "F4(d) split-defaults c{compat} call site must refuse"
            );
        });
    }
}

/// `[dcl.link]/4`: whole-opening `extern "C++"` renames (no cuts) succeed in
/// `with_retained_openings` and `with_split_segments`, while cuts inside
/// `extern "C++"` remain refused (WP-4710).
#[test]
fn whole_opening_extern_cxx_accepted_in_split() {
    const CXX_SRC: &str = "\
extern \"C++\" {
namespace legacy {
namespace route {
int moved() { return 11; }
}
}
}
namespace legacy::route {
int kept();
}
int legacy::route::kept() { return 23; }
";

    let sources = Sources::new("", CXX_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let roots: Vec<_> = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .map(|n| n.decl)
                .collect();
            assert_eq!(roots.len(), 2);
            let moved_root = roots[0];
            let kept_id = row(fe, CXX_SRC, "legacy::route::kept");
            let tu = NsRef::Real(ast.tu);

            let retained = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(respell_admissible(&retained, kept_id, 0, tu, false), Ok(vec![]));

            let whole_seg = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                &[seg(moved_root, None, None, SplitSide::Moved)],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(respell_admissible(&whole_seg, kept_id, 0, tu, false), Ok(vec![]));

            let applied = CXX_SRC.replacen("namespace legacy", "namespace mason", 1);
            clang(
                &sources,
                compat,
                &format!(
                    "{applied}\nint main() {{ return !(mason::route::moved() == 11 && legacy::route::kept() == 23); }}"
                ),
                None,
            );
        });
    }
}

/// `[dcl.link]/4, /6`: whole-opening renames under `extern "C"` remain refused.
#[test]
fn whole_opening_extern_c_refused_in_split() {
    const C_SRC: &str = "\
extern \"C\" {
namespace legacy {
int moved() { return 11; }
}
}
namespace legacy { int kept() { return 23; } }
";

    let c_sources = Sources::new("", C_SRC);
    for compat in ["19", "22"] {
        c_sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let moved_root = ast
                .namespace_defs()
                .find(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .unwrap()
                .decl;
            let linkage = ast
                .members(ast.tu)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::LinkageSpec)
                .unwrap();
            assert_eq!(
                RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[moved_root],
                    &[seg(moved_root, None, None, SplitSide::Moved)],
                    mason,
                    &[],
                )
                .unwrap_err(),
                SplitSegmentRefusal {
                    segment: Some(0),
                    opening: Some(moved_root),
                    boundary: Some(ast.namespace_def(moved_root).unwrap().namespace_kw),
                    decl: Some(linkage),
                    reason: R::UnsupportedForm,
                }
            );
        });
    }
}

/// WP-4731 + WP-4710: a using-declaration naming a C-language-linkage function
/// in a split holder/target scope refuses the C-linkage certificate
/// (`QualifierUnstable`) even when no declaration carries a default argument.
#[test]
fn split_segments_refuses_using_decl_naming_c_linkage_entity() {
    const SRC: &str = "\
extern \"C\" int c_fn(int x);
namespace legacy {
using ::c_fn;
extern \"C\" int c_fn(int x);
extern \"C\" int c_fn(int x);
}
extern \"C\" int c_fn(int x) { return x; }
int main() { return legacy::c_fn(1) == 1 ? 0 : 1; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let root = opening(fe, "main.cpp", "legacy");
            let legacy_ns = NsRef::Real(ast.primary_context(root));
            let cut = find_loc(fe, fe.main_file.unwrap(), SRC, "extern \"C\" int c_fn(int x);\n}");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let retained_offset =
                SRC.rfind("extern \"C\" int c_fn(int x);").unwrap() + "extern \"C\" int ".len();
            let retained_loc =
                fe.sm.loc(fe.main_file.unwrap(), u32::try_from(retained_offset).unwrap());
            let retained_id = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Redecl && r.range.lo == retained_loc).then_some(id)
                })
                .unwrap();
            let def_id = redecl_at_first(fe, SRC, "int c_fn(int x) { return x; }", "int ".len());
            for id in [retained_id, def_id] {
                for target in [NsRef::New(0), legacy_ns] {
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert_eq!(
                            respell_namespace_declarator_admissible(&session, id, 0, target, form),
                            Err(R::QualifierUnstable),
                            "split using-decl no-defaults c{compat} {target:?} {form:?}"
                        );
                    }
                }
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "split using-decl no-defaults c{compat} keep-as-written"
                );
            }
        });
    }
}
