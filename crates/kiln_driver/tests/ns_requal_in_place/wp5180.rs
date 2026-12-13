//! Certifying `RefRole::Nns` rows whose qualifier component names a projected
//! namespace (`NsRef::New`) across split and rename sessions (WP-5180).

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

/// Top-level (`legacy` in `legacy::Top`, `legacy::inner::S`), nested
/// (`inner` in `legacy::inner::S`, `inner::S`), and namespace-alias (`al` in
/// `legacy::al::fn()`, `al::fn()`) `RefRole::Nns` rows certify under both
/// whole-opening split (`with_retained_openings`, producing `NsRef::New`) and
/// in-place rename (`rename_ns`), verified against clang 19 and 22.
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
        "int use() {\n",
        "  legacy::Top t;\n",
        "  legacy::inner::S s;\n",
        "  return t.v() + s.v() + legacy::inner::fn() + legacy::al::fn() + legacy::inside();\n",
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
        "int use() {\n",
        "  acme::Top t;\n",
        "  acme::inner::S s;\n",
        "  return t.v() + s.v() + acme::inner::fn() + acme::al::fn() + acme::inside();\n",
        "}\n",
        "int main() { return use() == 140 ? 0 : 1; }\n",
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

            // Split projection: NsRef::New(0) = acme, NsRef::New(1) = acme::inner.
            assert_eq!(
                respell_admissible(&split, top_legacy, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&split, top_legacy, 1, tu, false),
                Err(R::UnsupportedForm)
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
                    respell_admissible_projected(&split, nested_legacy, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} nested_legacy projected rooted={rooted}"
                );
                for inner_row in [nested_inner, fn_inner] {
                    assert_eq!(
                        respell_admissible(&split, inner_row, 1, NsRef::New(0), rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} inner_row replaced=1 rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&split, inner_row, 1, rooted),
                        Ok(syms(fe, &["acme"])),
                        "c{compat} inner_row projected replaced=1 rooted={rooted}"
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
                assert_eq!(
                    respell_admissible(&split, tu_al, 1, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} tu_al replaced=1 rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&split, tu_al, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} tu_al projected replaced=1 rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible(&split, tu_al, 2, NsRef::New(1), rooted),
                    Ok(syms(fe, &["acme", "inner"])),
                    "c{compat} tu_al replaced=2 rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&split, tu_al, 2, rooted),
                    Ok(syms(fe, &["acme", "inner"])),
                    "c{compat} tu_al projected replaced=2 rooted={rooted}"
                );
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
/// certify `acme::` / `::acme::`.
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

            assert_eq!(
                respell_admissible(&session, unqual_inner, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, qual_inner, 1, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} qual_inner rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, qual_inner, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} qual_inner projected rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, qual_inner, 2, rooted),
                    Ok(syms(fe, &["acme", "inner"])),
                    "c{compat} qual_inner projected whole rooted={rooted}"
                );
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
                    respell_admissible_projected(&session, unqual_inner, 0, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat} unqual_inner projected rooted={rooted}"
                );
                // Explicit target on top-level `legacy` of `legacy::inner::Move` certifies
                // (verified against `Move`), whereas `projected` refuses because `legacy` is split.
                assert_eq!(
                    respell_admissible(&session, qual_legacy_move, 1, NsRef::New(0), rooted),
                    Ok(syms(fe, &["acme"])),
                );
                assert_eq!(
                    respell_admissible_projected(&session, qual_legacy_move, 1, rooted),
                    Err(R::QualifierUnstable),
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

/// Inline-set `RefRole::Nns` (`legacy::sub::S` skipping inline `v1`) certifies
/// through `acme`'s inline set (`acme::v1`), and refuses `QualifierUnstable`
/// when an inline sibling in the destination namespace makes `acme::sub`
/// ambiguous across two `NsRef::New` entries.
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
                    respell_admissible_projected(&session, sub_omitted, 1, rooted),
                    Ok(syms(fe, &["acme", "v1"])),
                );
                assert_eq!(
                    respell_admissible_projected(&session, sub_omitted, 2, rooted),
                    Ok(syms(fe, &["acme", "v1", "sub"])),
                );
                assert_eq!(
                    respell_admissible_projected(&session, v1_row, 1, rooted),
                    Ok(syms(fe, &["acme"])),
                );
                assert_eq!(
                    respell_admissible_projected(&session, sub_explicit, 2, rooted),
                    Ok(syms(fe, &["acme", "v1"])),
                );
            }
        });
        clang(&ok_sources, compat, &ok_edited, None);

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
                    respell_admissible_projected(&session, sub_row, 2, rooted),
                    Ok(syms(fe, &["acme", "v1"])),
                );
            }
        });
        clang(&ambig_sources, compat, ambig_bad, Some("error:"));
    }
}

/// Refused collision twins (all returning `Err(RequalReason::QualifierUnstable)`):
/// (a) enclosing struct/namespace shadowing destination `acme` (unrooted refuses,
/// rooted `::acme` certifies),
/// (b) `using`-directive collision bringing in `other::acme`,
/// (c) split namespace (`inner` split across retained `legacy::inner` and moved
/// `acme::inner`) with both `projected_ref_owner` refusal and unqualified
/// ambiguity via `using namespace legacy; using namespace acme;`,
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
                    respell_admissible_projected(&session, inner, 1, false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, inner, 1, true),
                    Ok(syms(fe, &["acme"])),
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
            for row in [top_leg, inner] {
                assert_eq!(
                    respell_admissible_projected(&session, row, 1, false),
                    Err(R::QualifierUnstable),
                );
                assert_eq!(
                    respell_admissible_projected(&session, row, 1, true),
                    Ok(syms(fe, &["acme"])),
                );
            }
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

            // Split namespace refuses projected ownership on its Nns row.
            assert_eq!(session.projected_ref_owner(moved_inner), Err(R::QualifierUnstable));
            assert_eq!(
                respell_admissible_projected(&session, moved_inner, 0, true),
                Err(R::QualifierUnstable),
            );
            // Unqualified `inner` is ambiguous across Real(inner) and New(1) -> refuses.
            assert_eq!(
                respell_admissible(&session, moved_inner, 0, tu, false),
                Err(R::QualifierUnstable),
            );
            // Explicit target `acme` certifies `::acme::inner::Moved` and refuses `Stayed`.
            assert_eq!(
                requal_admissible(&session, moved_inner, NsRef::New(0), true),
                Ok(syms(fe, &["acme"])),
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
