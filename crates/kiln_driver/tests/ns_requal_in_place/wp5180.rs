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
///   refuses `QualifierUnstable` rather than bypassing member-step checking.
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
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme = [ast.symbols().intern("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &acme)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            let q_nns = ref_in(fe, source, "legacy::f(0);", "", RefRole::Nns);
            let r_nns = ref_in(fe, source, "legacy::g(0);", "", RefRole::Nns);
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&session, q_nns, 1, rooted),
                    Ok(syms(fe, &["acme", "v1"])),
                    "c{compat} inline callee Nns must delegate to member step rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, r_nns, 1, rooted),
                    Err(R::QualifierUnstable),
                    "c{compat} using-decl callee Nns must delegate to member step rooted={rooted}"
                );
            }
        });
    }
}
