//! Certifying `RefRole::Nns` rows whose qualifier component names a projected
//! namespace (`NsRef::New`) across split and counterfactual rename sessions
//! (`[basic.lookup.qual]`, `[namespace.def]`, `[namespace.memdef]`,
//! `[namespace.udir]`, `[namespace.alias]`, `[over.over]`, WP-5180).

use kiln_ast::decl::DeclKind;
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, requal_admissible, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use RequalReason as R;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, plus: usize) -> Loc {
    let offset = source.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + plus;
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn ref_in(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let loc = at(fe, source, needle, prefix.len());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {needle:?} + {prefix:?}"))
}

fn syms(fe: &FrontEnd<'_, '_>, names: &[&str]) -> Vec<Symbol> {
    names.iter().map(|n| fe.ast.symbols().intern(n)).collect()
}

fn opening_nth(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    fe.ast
        .namespace_defs()
        .filter(|def| {
            fe.ast
                .decls
                .get(def.decl)
                .name()
                .as_ident()
                .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name} opening #{nth}"))
        .decl
}

/// Top-level (`legacy` in `legacy::Top`, `legacy::inner::S`), nested (`inner`
/// in `legacy::inner::S`, `inner::S`), namespace-alias (`al` in
/// `legacy::al::fn()`, `al::fn()`, and `namespace ext_al = legacy::inner;`),
/// and `using`-directive (`using namespace legacy::inner;`) `RefRole::Nns` rows
/// certify under both whole-opening split (`with_retained_openings`, producing
/// `NsRef::New`) and in-place rename (`rename_ns`), verified against clang 19
/// and 22 (`[basic.lookup.qual]`, `[namespace.def]`, `[namespace.alias]`,
/// `[namespace.udir]`).
#[test]
#[allow(clippy::too_many_lines, reason = "verifies split and rename Nns rows with clang 19/22")]
fn wp5180_top_level_nested_and_alias_nns_whole_move_and_rename() {
    let source = concat!(
        "namespace legacy {\n",
        "  struct Top { static int v() { return 10; } };\n",
        "  namespace inner {\n",
        "    struct S { static int v() { return 20; } };\n",
        "    int fn() { return 30; }\n",
        "  }\n",
        "  namespace al = inner;\n",
        "  int inside() { return inner::S::v() + al::fn(); }\n",
        "}\n",
        "namespace ext_al = legacy::inner;\n",
        "int via_udir() {\n",
        "  using namespace legacy::inner;\n",
        "  return fn();\n",
        "}\n",
        "int use() {\n",
        "  legacy::Top t;\n",
        "  legacy::inner::S s;\n",
        "  return t.v() + s.v() + legacy::inner::fn() + legacy::al::fn()\n",
        "      + legacy::inside() + ext_al::fn() + via_udir();\n",
        "}\n",
    );
    let edited_acme = concat!(
        "namespace acme {\n",
        "  struct Top { static int v() { return 10; } };\n",
        "  namespace inner {\n",
        "    struct S { static int v() { return 20; } };\n",
        "    int fn() { return 30; }\n",
        "  }\n",
        "  namespace al = inner;\n",
        "  int inside() { return inner::S::v() + al::fn(); }\n",
        "}\n",
        "namespace ext_al = acme::inner;\n",
        "int via_udir() {\n",
        "  using namespace acme::inner;\n",
        "  return fn();\n",
        "}\n",
        "int use() {\n",
        "  acme::Top t;\n",
        "  acme::inner::S s;\n",
        "  return t.v() + s.v() + acme::inner::fn() + acme::al::fn()\n",
        "      + acme::inside() + ext_al::fn() + via_udir();\n",
        "}\n",
        "int main() { return use() == 200 ? 0 : 1; }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let legacy_primary = ast.primary_context(legacy_op);
            let acme = ast.symbols().intern("acme");
            let split =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[legacy_op], acme, &[])
                    .unwrap();

            let top_legacy = ref_in(fe, source, "legacy::Top t;", "", RefRole::Nns);
            let nested_legacy = ref_in(fe, source, "legacy::inner::S s;", "", RefRole::Nns);
            let nested_inner = ref_in(fe, source, "legacy::inner::S s;", "legacy::", RefRole::Nns);
            let fn_inner = ref_in(fe, source, "legacy::inner::fn()", "legacy::", RefRole::Nns);
            let inside_inner = ref_in(fe, source, "inner::S::v()", "", RefRole::Nns);
            let inside_al = ref_in(fe, source, "al::fn()", "", RefRole::Nns);
            let tu_al = ref_in(fe, source, "legacy::al::fn()", "legacy::", RefRole::Nns);
            let ext_al_legacy = ref_in(
                fe,
                source,
                "namespace ext_al = legacy::inner;",
                "namespace ext_al = ",
                RefRole::Nns,
            );
            let udir_legacy = ref_in(
                fe,
                source,
                "using namespace legacy::inner;",
                "using namespace ",
                RefRole::Nns,
            );

            // Split projection: NsRef::New(0) = acme, NsRef::New(1) = acme::inner.
            // Member prefixes delegate to their member step (WP-5202).
            assert_eq!(split.projected_ref_owner(top_legacy), Ok(NsRef::New(0)));
            assert_eq!(split.projected_ref_owner(nested_legacy), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(nested_inner), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(fn_inner), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(tu_al), Ok(NsRef::New(1)));
            assert_eq!(
                respell_admissible(&split, top_legacy, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&split, top_legacy, 1, tu, false),
                Err(R::QualifierUnstable)
            );
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&split, top_legacy, 1, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} top_legacy rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&split, top_legacy, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} top_legacy projected rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible(&split, nested_legacy, 1, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} nested_legacy rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&split, nested_legacy, 2, rooted),
                    Ok(syms(fe, &["acme", "inner"])),
                    "c{compat} nested_legacy projected rooted={rooted}"
                );
                for inner_row in [nested_inner, fn_inner, tu_al] {
                    assert_eq!(
                        respell_admissible(&split, inner_row, 1, NsRef::New(0), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} inner_row replaced=1 rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&split, inner_row, 2, NsRef::New(1), rooted),
                        Ok(syms(fe, &["acme", "inner"])),
                        "c{compat} inner_row replaced=2 rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&split, inner_row, 2, rooted),
                        Ok(syms(fe, &["acme", "inner"])),
                        "c{compat} inner_row projected replaced=2 rooted={rooted}"
                    );
                }
                // `NamespaceAlias` and `UsingDirective` prefix `Nns` rows exercise
                // `FoundKey::Namespace(NsRef::New)` directly on the `Nns` row.
                for non_member_prefix in [ext_al_legacy, udir_legacy] {
                    assert_eq!(
                        respell_admissible(&split, non_member_prefix, 1, NsRef::New(0), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} non_member_prefix explicit rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&split, non_member_prefix, 1, rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} non_member_prefix projected rooted={rooted}"
                    );
                }
            }
            // Unchanged unqualified Nns rows inside the moved opening certify.
            assert_eq!(respell_admissible(&split, inside_inner, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&split, inside_al, 0, tu, false), Ok(vec![]));

            // In-place rename (`rename_ns`): both single- and multi-component target paths.
            for target_names in [&["acme"][..], &["org", "acme"][..]] {
                let target_syms = syms(fe, target_names);
                let cf = NsCounterfactual {
                    rename_ns: &[(legacy_primary, &target_syms)],
                    ..NsCounterfactual::NONE
                };
                let renamed = RequalSession::new(ast, fe.sm, pp, &cf);
                let mut inner_syms = target_syms.clone();
                inner_syms.push(ast.symbols().intern("inner"));
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(
                            &renamed,
                            top_legacy,
                            1,
                            NsRef::Real(legacy_primary),
                            rooted,
                        ),
                        Ok(target_syms.clone()),
                    );
                    assert_eq!(
                        respell_admissible_projected(&renamed, top_legacy, 1, rooted),
                        Ok(target_syms.clone()),
                    );
                    assert_eq!(
                        respell_admissible_projected(&renamed, nested_inner, 1, rooted),
                        Ok(target_syms.clone()),
                    );
                    assert_eq!(
                        respell_admissible_projected(&renamed, nested_inner, 2, rooted),
                        Ok(inner_syms.clone()),
                    );
                }
            }
        });
        clang(&sources, compat, edited_acme, None);
    }
}

/// Nested `RefRole::Nns` inside a `with_split_segments` session where `legacy`
/// is split (`Keep` stays in `legacy`, `inner` moves wholly to `acme::inner`):
/// both qualified (`legacy::inner::Move`) and unqualified (`inner::Move` via
/// `requal_admissible`, `respell_admissible`, `respell_admissible_projected`)
/// certify consistently with their member step (`[basic.lookup.qual]`,
/// `[namespace.def]`, `[namespace.memdef]`).
#[test]
#[allow(clippy::too_many_lines, reason = "verifies split-segment Nns and requal with clang 19/22")]
fn wp5180_split_segments_nested_nns_and_unqualified_requal() {
    let source = concat!(
        "namespace legacy {\n",
        "  struct Keep { static int v() { return 1; } };\n",
        "  namespace inner {\n",
        "    struct Move { static int v() { return 2; } };\n",
        "  }\n",
        "  int inside_kept() { return inner::Move::v() + Keep::v(); }\n",
        "}\n",
        "int use() {\n",
        "  legacy::Keep k;\n",
        "  legacy::inner::Move m;\n",
        "  return k.v() + m.v() + legacy::inside_kept();\n",
        "}\n",
    );
    let edited = concat!(
        "namespace legacy {\n",
        "  struct Keep { static int v() { return 1; } };\n",
        "}\n",
        "namespace acme {\n",
        "  namespace inner {\n",
        "    struct Move { static int v() { return 2; } };\n",
        "  }\n",
        "}\n",
        "namespace legacy {\n",
        "  int inside_kept() { return acme::inner::Move::v() + Keep::v(); }\n",
        "}\n",
        "int use() {\n",
        "  legacy::Keep k;\n",
        "  acme::inner::Move m;\n",
        "  return k.v() + m.v() + legacy::inside_kept();\n",
        "}\n",
        "int main() { return use() == 6 ? 0 : 1; }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let lo = at(fe, source, "namespace inner {", 0);
            let hi = at(fe, source, "  int inside_kept()", 0);
            let seg =
                |start, end, side| OpeningWrapSegment { opening: legacy_op, start, end, side };
            let segments = [
                seg(None, Some(lo), SplitSide::Retained),
                seg(Some(lo), Some(hi), SplitSide::Moved),
                seg(Some(hi), None, SplitSide::Retained),
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy_op],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();

            let qual_legacy_move = ref_in(fe, source, "legacy::inner::Move m;", "", RefRole::Nns);
            let qual_inner = ref_in(fe, source, "legacy::inner::Move m;", "legacy::", RefRole::Nns);
            let unqual_inner = ref_in(fe, source, "inner::Move::v()", "", RefRole::Nns);
            let qual_legacy_keep = ref_in(fe, source, "legacy::Keep k;", "", RefRole::Nns);

            assert_eq!(session.projected_ref_owner(qual_legacy_move), Ok(NsRef::New(1)));
            assert_eq!(session.projected_ref_owner(qual_inner), Ok(NsRef::New(1)));
            assert_eq!(session.projected_ref_owner(unqual_inner), Ok(NsRef::New(1)));
            assert_eq!(
                respell_admissible(&session, unqual_inner, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            for rooted in [false, true] {
                for prefix in [qual_legacy_move, qual_inner] {
                    assert_eq!(
                        respell_admissible(&session, prefix, 1, NsRef::New(0), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} qual prefix replaced=1 rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, prefix, 2, rooted),
                        Ok(syms(fe, &["acme", "inner"])),
                        "c{compat} qual prefix projected replaced=2 rooted={rooted}"
                    );
                }
                assert_eq!(
                    requal_admissible(&session, unqual_inner, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} unqual_inner requal rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible(&session, unqual_inner, 0, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} unqual_inner respell rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, unqual_inner, 1, rooted),
                    Ok(syms(fe, &["acme", "inner"])),
                    "c{compat} unqual_inner projected rooted={rooted}"
                );
            }
            // Retained `legacy::Keep` keeps `legacy` and refuses moving to `acme`.
            assert_eq!(respell_admissible(&session, qual_legacy_keep, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, qual_legacy_keep, 1, NsRef::New(0), false),
                Err(R::QualifierUnstable),
            );
        });
        clang(&sources, compat, edited, None);
    }
}

fn check_inline_set_ok_and_ambig(
    ok_sources: &Sources,
    ok_src: &str,
    ambig_sources: &Sources,
    ambig_src: &str,
    compat: &str,
) {
    ok_sources.check(compat, |fe| {
        let ast = fe.ast;
        let legacy_op = opening(fe, "main.cpp", "legacy");
        let session = RequalSession::with_retained_openings(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[legacy_op],
            ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        let sub_omitted = ref_in(fe, ok_src, "legacy::sub::S::v()", "legacy::", RefRole::Nns);
        let v1_row = ref_in(fe, ok_src, "legacy::v1::sub::S::v()", "legacy::", RefRole::Nns);
        let sub_explicit =
            ref_in(fe, ok_src, "legacy::v1::sub::S::v()", "legacy::v1::", RefRole::Nns);
        for rooted in [false, true] {
            // Omitting inline `v1` resolves `sub` through `acme`'s inline set `acme::v1`.
            assert_eq!(
                respell_admissible(&session, sub_omitted, 1, NsRef::New(0), rooted),
                Ok(syms(fe, &["acme"])),
            );
            assert_eq!(
                respell_admissible_projected(&session, sub_omitted, 2, rooted),
                Ok(syms(fe, &["acme", "v1", "sub"])),
            );
            assert_eq!(
                respell_admissible(&session, v1_row, 1, NsRef::New(0), rooted),
                Ok(syms(fe, &["acme"])),
            );
            assert_eq!(
                respell_admissible(&session, sub_explicit, 2, NsRef::New(1), rooted),
                Ok(syms(fe, &["acme", "v1"])),
            );
            assert_eq!(
                respell_admissible_projected(&session, sub_explicit, 3, rooted),
                Ok(syms(fe, &["acme", "v1", "sub"])),
            );
        }
    });
    ambig_sources.check(compat, |fe| {
        let ast = fe.ast;
        let legacy_op = opening(fe, "main.cpp", "legacy");
        let session = RequalSession::with_retained_openings(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[legacy_op],
            ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        let sub_row =
            ref_in(fe, ambig_src, "legacy::v1::sub::S::v()", "legacy::v1::", RefRole::Nns);
        // Dropping `v1` to spell `acme::sub::S` finds both `acme::v1::sub` and `acme::v2::sub`.
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(&session, sub_row, 2, NsRef::New(0), rooted),
                Err(R::QualifierUnstable),
                "c{compat} ambiguous inline siblings must refuse rooted={rooted}"
            );
            // Keeping `v1` (`acme::v1::sub`) remains unambiguous and certifies.
            assert_eq!(
                respell_admissible(&session, sub_row, 2, NsRef::New(1), rooted),
                Ok(syms(fe, &["acme", "v1"])),
            );
            assert_eq!(
                respell_admissible_projected(&session, sub_row, 3, rooted),
                Ok(syms(fe, &["acme", "v1", "sub"])),
            );
        }
    });
}

/// Inline-set `RefRole::Nns` (`legacy::sub::S` skipping inline `v1`) certifies
/// through `acme`'s inline set (`acme::v1`), and refuses `QualifierUnstable`
/// when an inline sibling in the destination namespace makes `acme::sub`
/// ambiguous across two `NsRef::New` entries (`[basic.lookup.qual]`,
/// `[namespace.def]/8`).
#[test]
fn wp5180_inline_set_nns_certifies_and_sibling_collision_refuses() {
    let ok_src = concat!(
        "namespace legacy {\n",
        "  inline namespace v1 {\n",
        "    namespace sub {\n",
        "      struct S { static int v() { return 7; } };\n",
        "    }\n",
        "  }\n",
        "}\n",
        "int use() { return legacy::sub::S::v() + legacy::v1::sub::S::v(); }\n",
    );
    let ok_edited = format!(
        "{}\nint main() {{ return use() == 14 ? 0 : 1; }}\n",
        ok_src.replace("legacy", "acme")
    );
    let ambig_src = concat!(
        "namespace legacy {\n",
        "  inline namespace v1 { namespace sub { struct S { static int v() { return 7; } }; } }\n",
        "  inline namespace v2 { namespace sub { struct T {}; } }\n",
        "}\n",
        "int use() { return legacy::v1::sub::S::v(); }\n",
    );
    let ambig_bad = concat!(
        "namespace acme {\n",
        "  inline namespace v1 { namespace sub { struct S { static int v() { return 7; } }; } }\n",
        "  inline namespace v2 { namespace sub { struct T {}; } }\n",
        "}\n",
        "int use() { return acme::sub::S::v(); }\n",
        "int main() { return use() == 7 ? 0 : 1; }\n",
    );
    let ok_sources = Sources::new("", ok_src);
    let ambig_sources = Sources::new("", ambig_src);
    for compat in ["19", "22"] {
        check_inline_set_ok_and_ambig(&ok_sources, ok_src, &ambig_sources, ambig_src, compat);
        clang(&ok_sources, compat, &ok_edited, None);
        clang(&ambig_sources, compat, ambig_bad, Some("error:"));
    }
}

/// Refused collision twins (all returning `Err(RequalReason::QualifierUnstable)`,
/// `[basic.lookup.qual]`, `[namespace.def]`, `[namespace.udir]`,
/// `[namespace.alias]`):
/// (a) enclosing struct/namespace shadowing destination `acme` (unrooted refuses,
/// rooted `::acme` certifies),
/// (b) `using`-directive collision bringing in `other::acme`,
/// (c) split namespace (`inner` split across retained `legacy::inner` and moved
/// `acme::inner`) with member-step projection on `inner::Moved`, unqualified
/// ambiguity via `using namespace legacy; using namespace acme;`, and split-ns
/// refusal on a `NamespaceAlias` prefix,
/// (d) `with_placements` + `new_ns` shadowing `legacy` inside `wrap`.
#[test]
#[allow(clippy::too_many_lines, reason = "covers all four collision twins with clang 19/22 parity")]
fn wp5180_refused_collisions_and_split_namespace_twins() {
    // (a) Enclosing struct / namespace shadowing `acme`.
    let shadow_src = concat!(
        "namespace legacy {\n",
        "  namespace inner { struct S { static int v() { return 1; } }; }\n",
        "  struct Top { static int v() { return 2; } };\n",
        "}\n",
        "namespace wrap_struct {\n",
        "  struct acme {};\n",
        "  int f() { return legacy::Top::v() + legacy::inner::S::v(); }\n",
        "}\n",
        "namespace wrap_ns {\n",
        "  namespace acme { namespace inner { struct S {}; } struct Top {}; }\n",
        "  int g() { return legacy::Top::v() + legacy::inner::S::v(); }\n",
        "}\n",
    );
    let shadow_bad = format!(
        "{}\nint main() {{ return wrap_struct::f() + wrap_ns::g() == 6 ? 0 : 1; }}\n",
        shadow_src.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "acme::")
    );
    let shadow_ok = format!(
        "{}\nint main() {{ return wrap_struct::f() + wrap_ns::g() == 6 ? 0 : 1; }}\n",
        shadow_src
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::", "::acme::")
    );

    // (b) `using`-directive collision bringing in `other::acme`.
    let udir_src = concat!(
        "namespace legacy {\n",
        "  namespace inner { struct S { static int v() { return 3; } }; }\n",
        "  struct Top { static int v() { return 4; } };\n",
        "}\n",
        "namespace other {\n",
        "  namespace acme { namespace inner { struct S {}; } struct Top {}; }\n",
        "}\n",
        "using namespace other;\n",
        "int h() { return legacy::Top::v() + legacy::inner::S::v(); }\n",
    );
    let udir_bad = format!(
        "{}\nint main() {{ return h() == 7 ? 0 : 1; }}\n",
        udir_src.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "acme::")
    );
    let udir_ok = format!(
        "{}\nint main() {{ return h() == 7 ? 0 : 1; }}\n",
        udir_src.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "::acme::")
    );

    // (c) Split `inner` namespace across retained and moved openings, plus
    // ambiguity when both `legacy` and `acme` are nominated at TU scope.
    let split_src = concat!(
        "namespace legacy::inner { struct Moved { static int v() { return 5; } }; }\n",
        "namespace legacy::inner { struct Stayed { static int v() { return 6; } }; }\n",
        "using namespace legacy;\n",
        "namespace split_al = legacy::inner;\n",
        "int use() { return inner::Moved::v() + legacy::inner::Stayed::v(); }\n",
    );
    let split_bad = concat!(
        "namespace acme::inner { struct Moved { static int v() { return 5; } }; }\n",
        "namespace legacy::inner { struct Stayed { static int v() { return 6; } }; }\n",
        "using namespace legacy;\n",
        "using namespace acme;\n",
        "int use() { return inner::Moved::v() + legacy::inner::Stayed::v(); }\n",
        "int main() { return use() == 11 ? 0 : 1; }\n",
    );
    let split_ok = concat!(
        "namespace acme::inner { struct Moved { static int v() { return 5; } }; }\n",
        "namespace legacy::inner { struct Stayed { static int v() { return 6; } }; }\n",
        "using namespace legacy;\n",
        "using namespace acme;\n",
        "int use() { return ::acme::inner::Moved::v() + ::legacy::inner::Stayed::v(); }\n",
        "int main() { return use() == 11 ? 0 : 1; }\n",
    );

    // (d) `with_placements` + `new_ns` creating a shadowing `wrap::legacy`.
    let place_src = concat!(
        "namespace legacy { struct S { static int v() { return 9; } }; }\n",
        "namespace donor { int dummy; }\n",
        "namespace wrap {\n",
        "  int f() { return legacy::S::v(); }\n",
        "}\n",
    );
    let place_bad = concat!(
        "namespace legacy { struct S { static int v() { return 9; } }; }\n",
        "namespace wrap {\n",
        "  namespace legacy { int dummy; }\n",
        "  int f() { return legacy::S::v(); }\n",
        "}\n",
        "int main() { return wrap::f() == 9 ? 0 : 1; }\n",
    );
    let place_ok = concat!(
        "namespace legacy { struct S { static int v() { return 9; } }; }\n",
        "namespace wrap {\n",
        "  namespace legacy { int dummy; }\n",
        "  int f() { return ::legacy::S::v(); }\n",
        "}\n",
        "int main() { return wrap::f() == 9 ? 0 : 1; }\n",
    );

    let shadow_sources = Sources::new("", shadow_src);
    let udir_sources = Sources::new("", udir_src);
    let split_sources = Sources::new("", split_src);
    let place_sources = Sources::new("", place_src);

    for compat in ["19", "22"] {
        shadow_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy_op],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            for (needle, prefix) in [
                ("int f() { return legacy::Top::v()", "int f() { return "),
                ("int g() { return legacy::Top::v()", "int g() { return "),
            ] {
                let leg = ref_in(fe, shadow_src, needle, prefix, RefRole::Nns);
                assert_eq!(
                    respell_admissible(&session, leg, 1, NsRef::New(0), false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, leg, 1, false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, leg, 1, true),
                    Ok(syms(fe, &["acme"])),
                );
            }
            for (needle, prefix) in [
                (
                    "int f() { return legacy::Top::v() + legacy::inner::S::v();",
                    "int f() { return legacy::Top::v() + legacy::",
                ),
                (
                    "int g() { return legacy::Top::v() + legacy::inner::S::v();",
                    "int g() { return legacy::Top::v() + legacy::",
                ),
            ] {
                let inner = ref_in(fe, shadow_src, needle, prefix, RefRole::Nns);
                assert_eq!(
                    respell_admissible(&session, inner, 1, NsRef::New(0), false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible(&session, inner, 1, NsRef::New(0), true),
                    Ok(syms(fe, &["acme"])),
                );
                assert_eq!(
                    respell_admissible_projected(&session, inner, 2, false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, inner, 2, true),
                    Ok(syms(fe, &["acme", "inner"])),
                );
            }
        });
        clang(&shadow_sources, compat, &shadow_bad, Some("error:"));
        clang(&shadow_sources, compat, &shadow_ok, None);

        udir_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy_op],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let top_leg = ref_in(fe, udir_src, "legacy::Top::v()", "", RefRole::Nns);
            let inner = ref_in(fe, udir_src, "legacy::inner::S::v()", "legacy::", RefRole::Nns);
            assert_eq!(
                respell_admissible_projected(&session, top_leg, 1, false),
                Err(R::QualifierUnstable),
            );
            assert_eq!(
                respell_admissible_projected(&session, top_leg, 1, true),
                Ok(syms(fe, &["acme"])),
            );
            assert_eq!(
                respell_admissible(&session, inner, 1, NsRef::New(0), false),
                Err(R::QualifierUnstable),
            );
            assert_eq!(
                respell_admissible(&session, inner, 1, NsRef::New(0), true),
                Ok(syms(fe, &["acme"])),
            );
            assert_eq!(
                respell_admissible_projected(&session, inner, 2, false),
                Err(R::QualifierUnstable),
            );
            assert_eq!(
                respell_admissible_projected(&session, inner, 2, true),
                Ok(syms(fe, &["acme", "inner"])),
            );
        });
        clang(&udir_sources, compat, &udir_bad, Some("error:"));
        clang(&udir_sources, compat, &udir_ok, None);

        split_sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let op0 = opening_nth(fe, "inner", 0);
            let acme = ast.symbols().intern("acme");
            let acme_path = [acme];
            let added = [AddedUsingDirective {
                at: at(fe, split_src, "int use()", 0),
                written: &acme_path,
                rooted: false,
                target: &acme_path,
                guard: false,
                at_boundary: None,
            }];
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                acme,
                &added,
            )
            .unwrap();
            let moved_inner = ref_in(fe, split_src, "inner::Moved::v()", "", RefRole::Nns);
            let stayed_inner =
                ref_in(fe, split_src, "legacy::inner::Stayed::v()", "legacy::", RefRole::Nns);
            let split_al_legacy = ref_in(
                fe,
                split_src,
                "namespace split_al = legacy::inner;",
                "namespace split_al = ",
                RefRole::Nns,
            );

            // Under WP-5202, `moved_inner` delegates to `Moved` (`NsRef::New(1)`),
            // whereas a `NamespaceAlias` prefix of a split namespace still refuses
            // for both explicit and projected targets.
            assert_eq!(session.projected_ref_owner(moved_inner), Ok(NsRef::New(1)));
            assert_eq!(
                respell_admissible(&session, split_al_legacy, 1, NsRef::New(0), true),
                Err(R::QualifierUnstable),
            );
            assert_eq!(
                respell_admissible_projected(&session, split_al_legacy, 1, true),
                Err(R::QualifierUnstable),
            );
            // Unqualified `inner` is ambiguous across Real(inner) and New(1) -> refuses.
            assert_eq!(
                respell_admissible(&session, moved_inner, 0, tu, false),
                Err(R::QualifierUnstable),
            );
            // Explicit target `acme` and projected target `acme::inner` certify `Moved`
            // and refuse `Stayed`.
            assert_eq!(
                requal_admissible(&session, moved_inner, NsRef::New(0), true),
                Ok(syms(fe, &["acme"])),
            );
            assert_eq!(
                respell_admissible_projected(&session, moved_inner, 1, true),
                Ok(syms(fe, &["acme", "inner"])),
            );
            assert_eq!(
                respell_admissible(&session, stayed_inner, 1, NsRef::New(0), true),
                Err(R::QualifierUnstable),
            );
        });
        clang(&split_sources, compat, split_bad, Some("error:"));
        clang(&split_sources, compat, split_ok, None);

        place_sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let wrap = ast.primary_context(opening(fe, "main.cpp", "wrap"));
            let donor = ast.primary_context(opening(fe, "main.cpp", "donor"));
            let dummy = ast
                .members(donor)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::Var)
                .expect("donor::dummy");
            let new_ns = [NewNs {
                parent: NsRef::Real(wrap),
                name: ast.symbols().intern("legacy"),
                inline: false,
            }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), dummy)],
                remove: &[(NsRef::Real(donor), dummy)],
                ..NsCounterfactual::NONE
            };
            let places = [(dummy, at(fe, place_src, "int f()", 0))];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let leg_nns = ref_in(fe, place_src, "legacy::S::v()", "", RefRole::Nns);
            assert_eq!(
                respell_admissible(&session, leg_nns, 0, tu, false),
                Err(R::QualifierUnstable),
            );
            assert_eq!(respell_admissible(&session, leg_nns, 0, tu, true), Ok(vec![]));
        });
        clang(&place_sources, compat, place_bad, Some("error:"));
        clang(&place_sources, compat, place_ok, None);
    }
}

/// Non-split `rename_ns` merge into an existing namespace (`[basic.lookup.qual]`,
/// `[namespace.def]`, `[dcl.spec.auto]`, `[over.over]`): a namespace `Nns`
/// prefix row certifies ONLY if its qualified member step certifies from that
/// site. Merging `legacy -> acme` when `::acme` already declares a colliding
/// overload (`int f(long)`) or tag (`struct T`) refuses `QualifierUnstable` on
/// both the `Nns` prefix rows (`legacy`, `inner`) and the terminal row, whereas
/// merging into an existing `::acme` with disjoint members certifies both rows
/// and compiles and runs under clang 19 and 22.
#[test]
#[allow(clippy::too_many_lines, reason = "covers refused and certified rename-merge twins")]
fn wp5180_non_split_rename_merge_nns_verifies_member_step() {
    // 1. Refused overload merge (`auto p = legacy::f;` and `int (*pf)(int) = legacy::f;`).
    let overload_src = concat!(
        "namespace acme { int f(long) { return 1; } }\n",
        "namespace legacy { int f(int) { return 2; } }\n",
        "auto p = legacy::f;\n",
        "int (*pf)(int) = legacy::f;\n",
        "int main() { return (p(0) == 2 && pf(0) == 2) ? 0 : 1; }\n",
    );
    let overload_bad = overload_src.replace("legacy", "acme");

    // 2. Refused colliding tag merge (`legacy::T t;`).
    let tag_src = concat!(
        "namespace acme { struct T { int a = 1; }; }\n",
        "namespace legacy { struct T { int b = 2; }; }\n",
        "int main() { legacy::T t; return t.b == 2 ? 0 : 1; }\n",
    );
    let tag_bad = tag_src.replace("legacy", "acme");

    // 3. Refused nested rename-merge (`legacy::inner::f` merging into existing `acme::inner`).
    let nested_src = concat!(
        "namespace acme { namespace inner { int f(long) { return 1; } } }\n",
        "namespace legacy { namespace inner { int f(int) { return 2; } } }\n",
        "auto p = legacy::inner::f;\n",
        "int main() { return p(0) == 2 ? 0 : 1; }\n",
    );
    let nested_bad = nested_src.replace("legacy", "acme");

    // 4. Certified disjoint rename-merge twin.
    let ok_src = concat!(
        "namespace acme { int other = 1; }\n",
        "namespace legacy { int x = 2; }\n",
        "int main() { return legacy::x == 2 ? 0 : 1; }\n",
    );
    let ok_unrooted = ok_src.replace("legacy", "acme");
    let ok_rooted =
        ok_src.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "::acme::");

    let overload_sources = Sources::new("", overload_src);
    let tag_sources = Sources::new("", tag_src);
    let nested_sources = Sources::new("", nested_src);
    let ok_sources = Sources::new("", ok_src);

    for compat in ["19", "22"] {
        overload_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let auto_nns =
                ref_in(fe, overload_src, "auto p = legacy::f;", "auto p = ", RefRole::Nns);
            let auto_fn =
                ref_in(fe, overload_src, "auto p = legacy::f;", "auto p = legacy::", RefRole::Expr);
            let ptr_nns = ref_in(
                fe,
                overload_src,
                "int (*pf)(int) = legacy::f;",
                "int (*pf)(int) = ",
                RefRole::Nns,
            );
            let ptr_fn = ref_in(
                fe,
                overload_src,
                "int (*pf)(int) = legacy::f;",
                "int (*pf)(int) = legacy::",
                RefRole::Expr,
            );
            for (label, row_id) in [
                ("auto_nns", auto_nns),
                ("auto_fn", auto_fn),
                ("ptr_nns", ptr_nns),
                ("ptr_fn", ptr_fn),
            ] {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} {label} explicit rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} {label} projected rooted={rooted}"
                    );
                }
            }
        });
        clang(&overload_sources, compat, &overload_bad, Some("error:"));

        tag_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let tag_nns = ref_in(fe, tag_src, "legacy::T t;", "", RefRole::Nns);
            let tag_ty = ref_in(fe, tag_src, "legacy::T t;", "legacy::", RefRole::Type);
            for (label, row_id) in [("tag_nns", tag_nns), ("tag_ty", tag_ty)] {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} {label} explicit rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} {label} projected rooted={rooted}"
                    );
                }
            }
        });
        clang(&tag_sources, compat, &tag_bad, Some("error:"));

        nested_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let inner_ns = ast.primary_context(opening_nth(fe, "inner", 1));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let leg_nns = ref_in(fe, nested_src, "legacy::inner::f;", "", RefRole::Nns);
            let in_nns = ref_in(fe, nested_src, "legacy::inner::f;", "legacy::", RefRole::Nns);
            let fn_row =
                ref_in(fe, nested_src, "legacy::inner::f;", "legacy::inner::", RefRole::Expr);
            for rooted in [false, true] {
                for row_id in [leg_nns, in_nns, fn_row] {
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Err(R::QualifierUnstable),
                    );
                }
                assert_eq!(
                    respell_admissible_projected(&session, leg_nns, 1, rooted),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, in_nns, 1, rooted),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible(&session, in_nns, 2, NsRef::Real(inner_ns), rooted),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, in_nns, 2, rooted),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, fn_row, 2, rooted),
                    Err(R::QualifierUnstable),
                );
            }
        });
        clang(&nested_sources, compat, &nested_bad, Some("error:"));

        ok_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let leg_nns = ref_in(fe, ok_src, "legacy::x == 2", "", RefRole::Nns);
            let x_row = ref_in(fe, ok_src, "legacy::x == 2", "legacy::", RefRole::Expr);
            for (label, row_id) in [("leg_nns", leg_nns), ("x_row", x_row)] {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} {label} explicit rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} {label} projected rooted={rooted}"
                    );
                }
            }
        });
        clang(&ok_sources, compat, &ok_unrooted, None);
        clang(&ok_sources, compat, &ok_rooted, None);
    }
}

/// In a non-split `rename_ns` session, a `RefRole::Nns` prefix of a qualified
/// direct-call callee delegates to its member step (`[basic.lookup.qual]`,
/// `[namespace.def]/inline`, `[namespace.udecl]`):
/// - `legacy::f(0)` where `f` is declared in `legacy::v1` (inline) projects its
///   `legacy` Nns row to `acme::v1` (`Ok([acme, v1])`), matching the member
///   step rather than the outer `legacy` namespace alone;
/// - `legacy::g(0)` where `g` is brought into `legacy` by `using other::g;`
///   moves with `legacy`, so both its `legacy` Nns row and `g` Expr row project
///   to `acme` (`Ok([acme])`) and compile and run under clang 19 and 22.
#[test]
fn wp5180_non_split_rename_qualified_callee_nns_delegates_to_member_step() {
    let source = concat!(
        "namespace other { int g(int) { return 3; } }\n",
        "namespace legacy {\n",
        "  inline namespace v1 { int f(int) { return 2; } }\n",
        "  using other::g;\n",
        "}\n",
        "int q = legacy::f(0);\n",
        "int r = legacy::g(0);\n",
    );
    let edited_unrooted = concat!(
        "namespace other { int g(int) { return 3; } }\n",
        "namespace acme {\n",
        "  inline namespace v1 { int f(int) { return 2; } }\n",
        "  using other::g;\n",
        "}\n",
        "int q = acme::v1::f(0);\n",
        "int r = acme::g(0);\n",
        "int main() { return (q == 2 && r == 3) ? 0 : 1; }\n",
    );
    let edited_rooted = concat!(
        "namespace other { int g(int) { return 3; } }\n",
        "namespace acme {\n",
        "  inline namespace v1 { int f(int) { return 2; } }\n",
        "  using other::g;\n",
        "}\n",
        "int q = ::acme::v1::f(0);\n",
        "int r = ::acme::g(0);\n",
        "int main() { return (q == 2 && r == 3) ? 0 : 1; }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let v1 = ast.primary_context(opening_nth(fe, "v1", 0));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let q_nns = ref_in(fe, source, "legacy::f(0);", "", RefRole::Nns);
            let q_expr = ref_in(fe, source, "legacy::f(0);", "legacy::", RefRole::Expr);
            let r_nns = ref_in(fe, source, "legacy::g(0);", "", RefRole::Nns);
            let r_expr = ref_in(fe, source, "legacy::g(0);", "legacy::", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(q_nns), Ok(NsRef::Real(v1)));
            assert_eq!(session.projected_ref_owner(q_expr), Ok(NsRef::Real(v1)));
            assert_eq!(session.projected_ref_owner(r_nns), Ok(NsRef::Real(legacy)));
            assert_eq!(session.projected_ref_owner(r_expr), Ok(NsRef::Real(legacy)));
            for rooted in [false, true] {
                for (label, row_id) in [("q_nns", q_nns), ("q_expr", q_expr)] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Ok(syms(fe, &["acme", "v1"])),
                        "c{compat} inline callee {label} must project to acme::v1 rooted={rooted}"
                    );
                }
                for (label, row_id) in [("r_nns", r_nns), ("r_expr", r_expr)] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} moving using-decl {label} must certify acme rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} moving using-decl callee {label} explicit rooted={rooted}"
                    );
                }
            }
        });
        clang(&sources, compat, edited_unrooted, None);
        clang(&sources, compat, edited_rooted, None);
    }
}

/// A namespace-scope `using`-declaration inside an inline namespace of a
/// renamed namespace (`legacy::v1`) projects to the moving `using`-declaration's
/// inline namespace (`[namespace.udecl]`, `[basic.lookup.qual]`,
/// `[namespace.def]/inline`), certifying both `acme::v1::g(0)` (projected) and
/// `acme::g(0)` (outer `legacy` target) on clang 19 and 22. `using enum`
/// declarations (`DeclKind::UsingEnum`) and split-opening `UsingShadow`s
/// project cleanly to their moving namespace while failing closed with
/// `NoEvidence` in edited lookup (since counterfactual `using`-set recomputation
/// only models namespace-qualified `DeclKind::Using`).
#[test]
#[allow(clippy::too_many_lines, reason = "checks rename_ns and split projections with clang 19/22")]
fn wp5242_moving_using_decl_in_inline_ns_and_using_enum() {
    let source = concat!(
        "namespace other {\n",
        "  int g(int) { return 3; }\n",
        "  enum Unscoped { UVal = 7 };\n",
        "  enum class Color { Red = 11, Blue = 22 };\n",
        "  enum class Shade { Green = 33 };\n",
        "}\n",
        "namespace legacy {\n",
        "  inline namespace v1 {\n",
        "    using other::g;\n",
        "    using other::UVal;\n",
        "    using enum other::Shade;\n",
        "  }\n",
        "  using enum other::Color;\n",
        "}\n",
        "int a = legacy::g(0);\n",
        "int b = legacy::v1::g(0);\n",
        "int u = legacy::UVal;\n",
        "int c = static_cast<int>(legacy::Red);\n",
        "int d = static_cast<int>(legacy::Green);\n",
        "int e = static_cast<int>(legacy::v1::Green);\n",
    );
    let edited_unrooted = concat!(
        "namespace other {\n",
        "  int g(int) { return 3; }\n",
        "  enum Unscoped { UVal = 7 };\n",
        "  enum class Color { Red = 11, Blue = 22 };\n",
        "  enum class Shade { Green = 33 };\n",
        "}\n",
        "namespace acme {\n",
        "  inline namespace v1 {\n",
        "    using other::g;\n",
        "    using other::UVal;\n",
        "    using enum other::Shade;\n",
        "  }\n",
        "  using enum other::Color;\n",
        "}\n",
        "int a = acme::v1::g(0);\n",
        "int a_outer = acme::g(0);\n",
        "int b = acme::v1::g(0);\n",
        "int u = acme::v1::UVal;\n",
        "int u_outer = acme::UVal;\n",
        "int main() {\n",
        "  return (a == 3 && a_outer == 3 && b == 3 && u == 7 && u_outer == 7) ? 0 : 1;\n",
        "}\n",
    );
    let edited_rooted = concat!(
        "namespace other {\n",
        "  int g(int) { return 3; }\n",
        "  enum Unscoped { UVal = 7 };\n",
        "  enum class Color { Red = 11, Blue = 22 };\n",
        "  enum class Shade { Green = 33 };\n",
        "}\n",
        "namespace acme {\n",
        "  inline namespace v1 {\n",
        "    using other::g;\n",
        "    using other::UVal;\n",
        "    using enum other::Shade;\n",
        "  }\n",
        "  using enum other::Color;\n",
        "}\n",
        "int a = ::acme::v1::g(0);\n",
        "int a_outer = ::acme::g(0);\n",
        "int b = ::acme::v1::g(0);\n",
        "int u = ::acme::v1::UVal;\n",
        "int u_outer = ::acme::UVal;\n",
        "int main() {\n",
        "  return (a == 3 && a_outer == 3 && b == 3 && u == 7 && u_outer == 7) ? 0 : 1;\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let legacy = ast.primary_context(legacy_op);
            let v1 = ast.primary_context(opening_nth(fe, "v1", 0));
            let acme_sym = ast.symbols().intern("acme");
            let acme = [acme_sym];

            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let renamed = RequalSession::new(ast, fe.sm, pp, &cf);
            let split =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[legacy_op], acme_sym, &[])
                    .unwrap();

            let a_nns = ref_in(fe, source, "legacy::g(0);", "", RefRole::Nns);
            let a_expr = ref_in(fe, source, "legacy::g(0);", "legacy::", RefRole::Expr);
            let b_leg = ref_in(fe, source, "legacy::v1::g(0);", "", RefRole::Nns);
            let b_v1 = ref_in(fe, source, "legacy::v1::g(0);", "legacy::", RefRole::Nns);
            let b_expr = ref_in(fe, source, "legacy::v1::g(0);", "legacy::v1::", RefRole::Expr);
            let u_nns = ref_in(fe, source, "legacy::UVal;", "", RefRole::Nns);
            let u_expr = ref_in(fe, source, "legacy::UVal;", "legacy::", RefRole::Expr);
            let c_nns = ref_in(fe, source, "legacy::Red)", "", RefRole::Nns);
            let c_expr = ref_in(fe, source, "legacy::Red)", "legacy::", RefRole::Expr);
            let d_nns = ref_in(fe, source, "legacy::Green)", "", RefRole::Nns);
            let d_expr = ref_in(fe, source, "legacy::Green)", "legacy::", RefRole::Expr);
            let e_v1 = ref_in(fe, source, "legacy::v1::Green)", "legacy::", RefRole::Nns);
            let e_expr = ref_in(fe, source, "legacy::v1::Green)", "legacy::v1::", RefRole::Expr);

            // Non-split `rename_ns`:
            assert_eq!(renamed.projected_ref_owner(a_nns), Ok(NsRef::Real(v1)));
            assert_eq!(renamed.projected_ref_owner(a_expr), Ok(NsRef::Real(v1)));
            assert_eq!(renamed.projected_ref_owner(u_expr), Ok(NsRef::Real(v1)));
            assert_eq!(renamed.projected_ref_owner(c_expr), Ok(NsRef::Real(legacy)));
            assert_eq!(renamed.projected_ref_owner(d_expr), Ok(NsRef::Real(v1)));

            // Split projection (`NsRef::New(0)` = `acme`, `NsRef::New(1)` = `acme::v1`):
            assert_eq!(split.projected_ref_owner(a_nns), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(a_expr), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(c_nns), Ok(NsRef::New(0)));
            assert_eq!(split.projected_ref_owner(c_expr), Ok(NsRef::New(0)));
            assert_eq!(split.projected_ref_owner(d_nns), Ok(NsRef::New(1)));
            assert_eq!(split.projected_ref_owner(d_expr), Ok(NsRef::New(1)));

            for rooted in [false, true] {
                for row_id in [a_nns, a_expr] {
                    assert_eq!(
                        respell_admissible_projected(&renamed, row_id, 1, rooted),
                        Ok(syms(fe, &["acme", "v1"])),
                        "c{compat} inline using-decl projected rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&renamed, row_id, 1, NsRef::Real(legacy), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} inline using-decl outer acme rooted={rooted}"
                    );
                }
                for row_id in [b_leg, b_v1, b_expr] {
                    assert_eq!(
                        respell_admissible_projected(&renamed, row_id, 2, rooted),
                        Ok(syms(fe, &["acme", "v1"])),
                        "c{compat} explicit v1 using-decl projected rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&renamed, row_id, 1, NsRef::Real(legacy), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} explicit v1 using-decl prefix-only rooted={rooted}"
                    );
                }
                assert_eq!(
                    respell_admissible_projected(&renamed, u_nns, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} inline using unscoped enumerator Nns rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&renamed, u_expr, 1, rooted),
                    Ok(syms(fe, &["acme", "v1"])),
                    "c{compat} inline using unscoped enumerator Expr rooted={rooted}"
                );
                // `using enum` fails closed with `NoEvidence` in counterfactual lookup.
                for row_id in [c_nns, c_expr, d_nns, d_expr] {
                    assert_eq!(
                        respell_admissible_projected(&renamed, row_id, 1, rooted),
                        Err(R::NoEvidence),
                        "c{compat} using enum fails closed with NoEvidence rooted={rooted}"
                    );
                }
                for row_id in [e_v1, e_expr] {
                    assert_eq!(
                        respell_admissible_projected(&renamed, row_id, 2, rooted),
                        Err(R::NoEvidence),
                        "c{compat} explicit v1 using enum fails closed rooted={rooted}"
                    );
                }
                // Split-opening `UsingShadow`s fail closed with `NoEvidence` in split lookup.
                for row_id in [a_nns, a_expr, c_nns, c_expr, d_nns, d_expr] {
                    assert_eq!(
                        respell_admissible_projected(&split, row_id, 1, rooted),
                        Err(R::NoEvidence),
                        "c{compat} split using/using-enum fails closed rooted={rooted}"
                    );
                }
            }
        });
        clang(&sources, compat, edited_unrooted, None);
        clang(&sources, compat, edited_rooted, None);
    }
}

/// Attack-surface controls for unmoved `using`-declarations
/// (`[namespace.udecl]`, `[basic.lookup.qual]`, `[namespace.def]/inline`):
/// - When `stay` / `keep::v1` do NOT move (both in an identity session and when
///   renaming `other -> acme`), `respell_admissible_projected` on `stay::g(0)`
///   and `keep::g(0)` (both `Nns` and `Expr` rows) refuses `QualifierUnstable`
///   rather than bypassing the `UsingShadow` to `acme::g(0)`.
/// - When `using base::g;` lives in an unmoved `other` reached only through
///   `using namespace other;` inside a renamed `legacy`, `legacy::g(0)` refuses
///   `QualifierUnstable` because the `using`-declaration's own namespace did
///   not move.
#[test]
fn wp5242_unmoved_using_decl_and_indirect_udir_refuse() {
    let source = concat!(
        "namespace other { int g(int) { return 3; } }\n",
        "namespace stay { using other::g; }\n",
        "namespace keep { inline namespace v1 { using other::g; } }\n",
        "int a = stay::g(0);\n",
        "int b = keep::g(0);\n",
    );
    let indirect_src = concat!(
        "namespace base { int g(int) { return 3; } }\n",
        "namespace other { using base::g; }\n",
        "namespace legacy { using namespace other; }\n",
        "int r = legacy::g(0);\n",
    );
    let sources = Sources::new("", source);
    let indirect_sources = Sources::new("", indirect_src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let other = ast.primary_context(opening(fe, "main.cpp", "other"));
            let acme = [ast.symbols().intern("acme")];

            let id_session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            let cf = NsCounterfactual { rename_ns: &[(other, &acme)], ..NsCounterfactual::NONE };
            let rename_other = RequalSession::new(ast, fe.sm, pp, &cf);

            let stay_nns = ref_in(fe, source, "stay::g(0);", "", RefRole::Nns);
            let stay_expr = ref_in(fe, source, "stay::g(0);", "stay::", RefRole::Expr);
            let keep_nns = ref_in(fe, source, "keep::g(0);", "", RefRole::Nns);
            let keep_expr = ref_in(fe, source, "keep::g(0);", "keep::", RefRole::Expr);
            let using_stay = ref_in(
                fe,
                source,
                "stay { using other::g;",
                "stay { using other::",
                RefRole::UsingDecl,
            );

            // Unchanged `stay::g(0)` and `keep::g(0)` certify in the identity session.
            assert_eq!(respell_admissible(&id_session, stay_nns, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&id_session, keep_nns, 0, tu, false), Ok(vec![]));

            for rooted in [false, true] {
                for (label, row_id) in [
                    ("stay_nns", stay_nns),
                    ("stay_expr", stay_expr),
                    ("keep_nns", keep_nns),
                    ("keep_expr", keep_expr),
                ] {
                    assert_eq!(
                        respell_admissible_projected(&id_session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} identity {label} must refuse bypassing shadow rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&rename_other, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} rename_other {label} must refuse unmoved ns rooted={rooted}"
                    );
                }
                // The `using other::g;` declarator itself still respells `other` -> `acme`.
                assert_eq!(
                    respell_admissible_projected(&rename_other, using_stay, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} using other::g declarator certifies acme rooted={rooted}"
                );
            }
        });

        indirect_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let r_nns = ref_in(fe, indirect_src, "legacy::g(0);", "", RefRole::Nns);
            let r_expr = ref_in(fe, indirect_src, "legacy::g(0);", "legacy::", RefRole::Expr);
            for rooted in [false, true] {
                for (label, row_id) in [("r_nns", r_nns), ("r_expr", r_expr)] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} unmoved using-decl via udir {label} must refuse rooted={rooted}"
                    );
                }
            }
        });
    }
}

/// Attack-surface collision refusals for moving `using`-declarations under
/// `rename_ns` merge (`[namespace.udecl]`, `[basic.lookup.qual]`,
/// `[namespace.def]/inline`, `[over.match.best]`):
/// - Merging `legacy` (with `using other::g; int g(double);`) into existing
///   `acme` containing `int g(int)` refuses `QualifierUnstable` on both `Nns`
///   and `Expr` rows (both ambiguous-conflict and silent-rebind twins).
/// - Merging `legacy` (with `using enum other::Color;`) into existing `acme`
///   containing `int Red` refuses `NoEvidence` (counterfactual lookup does not
///   recompute `DeclKind::UsingEnum`, failing closed).
/// - Merging `legacy::v1` (inline, with `using other::g;`) into existing `acme`
///   with `inline namespace v2 { int g(int); }` refuses outer `acme::g(0)`
///   (`QualifierUnstable`, clang rejects as ambiguous) while certifying exact
///   `acme::v1::g(0)` (`Ok([acme, v1])`, clang compiles and runs cleanly).
#[test]
#[allow(clippy::too_many_lines, reason = "covers four merge collision twins with clang 19/22")]
fn wp5242_using_decl_overload_and_rename_merge_collisions_refuse() {
    let conflict_src = concat!(
        "namespace other { int g(int) { return 3; } int g(long) { return 4; } }\n",
        "namespace acme { int g(int) { return 99; } }\n",
        "namespace legacy { using other::g; int g(double) { return 5; } }\n",
        "int r = legacy::g(0);\n",
        "int (*pf)(int) = &legacy::g;\n",
    );
    let conflict_bad = format!(
        "{}\nint main() {{ return (r == 3 && pf(0) == 3) ? 0 : 1; }}\n",
        conflict_src.replace("legacy", "acme")
    );

    let rebind_src = concat!(
        "namespace other { int g(long) { return 4; } }\n",
        "namespace acme { int g(int) { return 99; } }\n",
        "namespace legacy { using other::g; }\n",
        "int r = legacy::g(0);\n",
    );

    let enum_merge_src = concat!(
        "namespace other { enum class Color { Red = 1 }; }\n",
        "namespace acme { int Red = 99; }\n",
        "namespace legacy { using enum other::Color; }\n",
        "int r = static_cast<int>(legacy::Red);\n",
    );
    let enum_merge_bad = format!(
        "{}\nint main() {{ return r == 1 ? 0 : 1; }}\n",
        enum_merge_src.replace("legacy", "acme")
    );

    let inline_sibling_src = concat!(
        "namespace other { int g(int) { return 3; } }\n",
        "namespace acme { inline namespace v2 { int g(int) { return 99; } } }\n",
        "namespace legacy { inline namespace v1 { using other::g; } }\n",
        "int r = legacy::g(0);\n",
    );
    let inline_sibling_bad = format!(
        "{}\nint main() {{ return r == 3 ? 0 : 1; }}\n",
        inline_sibling_src.replace("legacy", "acme")
    );
    let inline_sibling_ok = format!(
        "{}\nint main() {{ return r == 3 ? 0 : 1; }}\n",
        inline_sibling_src
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::g(0)", "acme::v1::g(0)")
    );

    let conflict_sources = Sources::new("", conflict_src);
    let rebind_sources = Sources::new("", rebind_src);
    let enum_merge_sources = Sources::new("", enum_merge_src);
    let inline_sibling_sources = Sources::new("", inline_sibling_src);

    for compat in ["19", "22"] {
        conflict_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let rows = [
                ("call_nns", ref_in(fe, conflict_src, "legacy::g(0);", "", RefRole::Nns)),
                ("call_expr", ref_in(fe, conflict_src, "legacy::g(0);", "legacy::", RefRole::Expr)),
                ("addr_nns", ref_in(fe, conflict_src, "&legacy::g;", "&", RefRole::Nns)),
                ("addr_expr", ref_in(fe, conflict_src, "&legacy::g;", "&legacy::", RefRole::Expr)),
            ];
            for (label, row_id) in rows {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} conflict {label} projected rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} conflict {label} explicit rooted={rooted}"
                    );
                }
            }
        });
        clang(&conflict_sources, compat, &conflict_bad, Some("error:"));

        rebind_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let r_nns = ref_in(fe, rebind_src, "legacy::g(0);", "", RefRole::Nns);
            let r_expr = ref_in(fe, rebind_src, "legacy::g(0);", "legacy::", RefRole::Expr);
            for rooted in [false, true] {
                for (label, row_id) in [("r_nns", r_nns), ("r_expr", r_expr)] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} silent rebind {label} must refuse rooted={rooted}"
                    );
                }
            }
        });

        enum_merge_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let r_nns = ref_in(fe, enum_merge_src, "legacy::Red)", "", RefRole::Nns);
            let r_expr = ref_in(fe, enum_merge_src, "legacy::Red)", "legacy::", RefRole::Expr);
            for rooted in [false, true] {
                for (label, row_id) in [("r_nns", r_nns), ("r_expr", r_expr)] {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::NoEvidence),
                        "c{compat} using-enum merge collision {label} must refuse rooted={rooted}"
                    );
                }
            }
        });
        clang(&enum_merge_sources, compat, &enum_merge_bad, Some("error:"));

        inline_sibling_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let r_nns = ref_in(fe, inline_sibling_src, "legacy::g(0);", "", RefRole::Nns);
            let r_expr = ref_in(fe, inline_sibling_src, "legacy::g(0);", "legacy::", RefRole::Expr);
            for rooted in [false, true] {
                for (label, row_id) in [("r_nns", r_nns), ("r_expr", r_expr)] {
                    assert_eq!(
                        respell_admissible(&session, row_id, 1, NsRef::Real(legacy), rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} inline sibling outer acme::g {label} must refuse rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Ok(syms(fe, &["acme", "v1"])),
                        "c{compat} inline sibling acme::v1::g {label} certifies rooted={rooted}"
                    );
                }
            }
        });
        clang(&inline_sibling_sources, compat, &inline_sibling_bad, Some("error:"));
        clang(&inline_sibling_sources, compat, &inline_sibling_ok, None);
    }
}

/// Class-scope `using`-declarations — including inherited constructors
/// (`ConstructorUsingShadow`, `[namespace.udecl]`, `[class.inhctor.init]`) and
/// class-scope member `UsingShadow`s — remain `NotNamespaceMember` even when
/// their enclosing class's namespace is renamed, while the enclosing namespace
/// prefix qualifying the class itself still certifies `Ok([acme])`.
#[test]
fn wp5242_inherited_constructors_and_class_scope_using_stay_refused() {
    let source = concat!(
        "namespace legacy {\n",
        "  struct Base { Base(int v) : x(v) {} static int sm() { return 8; } int x; };\n",
        "  struct Derived : Base { using Base::Base; using Base::sm; };\n",
        "}\n",
        "int use() {\n",
        "  legacy::Derived d(7);\n",
        "  return d.x + legacy::Derived::sm();\n",
        "}\n",
    );
    let edited_unrooted = format!(
        "{}\nint main() {{ return use() == 15 ? 0 : 1; }}\n",
        source.replace("legacy", "acme")
    );
    let edited_rooted = format!(
        "{}\nint main() {{ return use() == 15 ? 0 : 1; }}\n",
        source.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "::acme::")
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let ctor_shadow = ast
                .decls
                .ids()
                .find(|&d| ast.decls.get(d).kind() == DeclKind::ConstructorUsingShadow)
                .expect("ConstructorUsingShadow");
            let sm_shadow = ast
                .decls
                .ids()
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingShadow)
                .expect("class-scope UsingShadow");
            assert_eq!(session.projected_owner(ctor_shadow), Err(R::NotNamespaceMember));
            assert_eq!(session.projected_owner(sm_shadow), Err(R::NotNamespaceMember));

            let using_ctor =
                ref_in(fe, source, "using Base::Base;", "using Base::", RefRole::UsingDecl);
            let using_sm =
                ref_in(fe, source, "using Base::sm;", "using Base::", RefRole::UsingDecl);
            let derived_sm =
                ref_in(fe, source, "legacy::Derived::sm()", "legacy::Derived::", RefRole::Expr);
            let derived_nns = ref_in(fe, source, "legacy::Derived d(7);", "", RefRole::Nns);
            let sm_leg_nns = ref_in(fe, source, "legacy::Derived::sm()", "", RefRole::Nns);

            assert_eq!(session.projected_ref_owner(using_ctor), Err(R::NotNamespaceMember));
            assert_eq!(session.projected_ref_owner(using_sm), Err(R::NotNamespaceMember));
            assert_eq!(session.projected_ref_owner(derived_sm), Err(R::NotNamespaceMember));
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&session, using_ctor, 1, rooted),
                    Err(R::NotNamespaceMember),
                    "c{compat} inherited ctor using Base::Base must refuse rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, using_sm, 1, rooted),
                    Err(R::NotNamespaceMember),
                    "c{compat} class-scope using Base::sm must refuse rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, derived_sm, 2, rooted),
                    Err(R::NotNamespaceMember),
                    "c{compat} class-scope Derived::sm() must refuse rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, derived_nns, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} legacy::Derived Nns certifies acme rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, sm_leg_nns, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} legacy::Derived::sm() prefix certifies acme rooted={rooted}"
                );
            }
        });
        clang(&sources, compat, &edited_unrooted, None);
        clang(&sources, compat, &edited_rooted, None);
    }
}

/// Re-homed namespace (`rehome_ns: &[(legacy, NsRef::Real(outer))]`) coverage
/// for moving and unmoved `using`-declarations (`[namespace.udecl]`,
/// `[basic.lookup.qual]`, `[namespace.def]/inline`):
/// - `legacy::g(0)` (via `using other::g;`), `legacy::h(0)` (via
///   `using ::other::h;`), and `legacy::h2(0)` (via
///   `inline namespace v1 { using ::other::h2; }`) inside re-homed `legacy`
///   project `projected_ref_owner` to `Real(legacy)` / `Real(v1)` (matching
///   plain member `legacy::f(0)`), and `respell_admissible_projected` pins the
///   exact `Err(NoEvidence)` refusal alongside `legacy::f(0)` (re-homed
///   namespaces carry no exact file-text opening position under
///   `LookupLimit::Site`).
/// - Unmoved `using`-declarations outside `legacy` (`stay::g(0)`, `stay::h(0)`)
///   keep their underlying target's `projected_ref_owner` (`Real(other)`) and
///   refuse `QualifierUnstable` on `respell_admissible_projected`, while
///   unmoved `keep::f(0)` (`using legacy::f;`) keeps `Real(legacy)` and
///   refuses `NoEvidence` alongside `legacy::f(0)`.
#[test]
fn wp5242_rehome_ns_moving_and_unmoved_using_decls() {
    let source = concat!(
        "namespace other {\n",
        "  int g(int) { return 3; }\n",
        "  int h(int) { return 4; }\n",
        "  int h2(int) { return 5; }\n",
        "}\n",
        "namespace outer {}\n",
        "namespace legacy {\n",
        "  int f(int) { return 2; }\n",
        "  using other::g;\n",
        "  using ::other::h;\n",
        "  inline namespace v1 { using ::other::h2; }\n",
        "}\n",
        "namespace stay {\n",
        "  using other::g;\n",
        "  using ::other::h;\n",
        "}\n",
        "namespace keep { using legacy::f; }\n",
        "int q = legacy::f(0);\n",
        "int r = legacy::g(0);\n",
        "int rh = legacy::h(0);\n",
        "int rh2 = legacy::h2(0);\n",
        "int sg = stay::g(0);\n",
        "int sh = stay::h(0);\n",
        "int kf = keep::f(0);\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let other = ast.primary_context(opening(fe, "main.cpp", "other"));
            let outer = ast.primary_context(opening(fe, "main.cpp", "outer"));
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let v1 = ast.primary_context(opening_nth(fe, "v1", 0));
            let cf = NsCounterfactual {
                rehome_ns: &[(legacy, NsRef::Real(outer))],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let pair = |needle: &str, prefix: &str| {
                (
                    ref_in(fe, source, needle, "", RefRole::Nns),
                    ref_in(fe, source, needle, prefix, RefRole::Expr),
                )
            };
            let (plain_nns, plain_expr) = pair("legacy::f(0);", "legacy::");
            let (unrooted_nns, unrooted_expr) = pair("legacy::g(0);", "legacy::");
            let (global_nns, global_expr) = pair("legacy::h(0);", "legacy::");
            let (inline_nns, inline_expr) = pair("legacy::h2(0);", "legacy::");
            let (stay_rel_nns, stay_rel_expr) = pair("stay::g(0);", "stay::");
            let (stay_abs_nns, stay_abs_expr) = pair("stay::h(0);", "stay::");
            let (keep_nns, keep_expr) = pair("keep::f(0);", "keep::");

            let rehome_rows = [
                ("plain_nns", plain_nns, legacy),
                ("plain_expr", plain_expr, legacy),
                ("unrooted_nns", unrooted_nns, legacy),
                ("unrooted_expr", unrooted_expr, legacy),
                ("global_nns", global_nns, legacy),
                ("global_expr", global_expr, legacy),
                ("inline_nns", inline_nns, v1),
                ("inline_expr", inline_expr, v1),
                ("keep_nns", keep_nns, legacy),
                ("keep_expr", keep_expr, legacy),
            ];
            let stay_rows = [
                ("stay_rel_nns", stay_rel_nns),
                ("stay_rel_expr", stay_rel_expr),
                ("stay_abs_nns", stay_abs_nns),
                ("stay_abs_expr", stay_abs_expr),
            ];

            // Moving `using`-decls in re-homed `legacy` / `legacy::v1` project to
            // `Real(legacy)` / `Real(v1)`; unmoved `stay` / `keep` keep their target.
            for (_, row_id, expected) in rehome_rows {
                assert_eq!(session.projected_ref_owner(row_id), Ok(NsRef::Real(expected)));
            }
            for (_, row_id) in stay_rows {
                assert_eq!(session.projected_ref_owner(row_id), Ok(NsRef::Real(other)));
            }

            for rooted in [false, true] {
                for (label, row_id, _) in rehome_rows {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::NoEvidence),
                        "c{compat} rehome {label} pins NoEvidence rooted={rooted}"
                    );
                }
                for (label, row_id) in stay_rows {
                    assert_eq!(
                        respell_admissible_projected(&session, row_id, 1, rooted),
                        Err(R::QualifierUnstable),
                        "c{compat} rehome unmoved {label} must refuse rooted={rooted}"
                    );
                }
            }
        });
    }
}
