//! Unmoved namespace-scope (and translation-unit-scope) `using`-declaration and
//! `using enum` shadows targeting non-namespace-member enumerators
//! (`[namespace.udecl]`, `[enum.udecl]`, `[basic.lookup.qual]`, WP-5578).

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{RefRole, RouteKind};
use kiln_driver::{
    MemberDeclaratorForm, projected_respell_target, respell_admissible,
    respell_admissible_projected, respell_member_declarator_in_place,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use RequalReason as R;

use super::macro_openings::{
    apply_edits, multi_file_sources, root_openings_in, run_edited_with_clang,
};
use super::*;

const TARGET_ARGS_20: &[&str] = &["-std=c++20", "--target=x86_64-unknown-linux-gnu"];
const TARGET_ARGS_17: &[&str] = &["-std=c++17", "--target=x86_64-unknown-linux-gnu"];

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

fn ns_primary(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    fe.ast
        .namespace_defs()
        .find_map(|def| {
            let sym = fe.ast.decls.get(def.decl).name().as_ident()?;
            (fe.ast.symbols().as_str(sym) == name).then(|| fe.ast.primary_context(def.decl))
        })
        .unwrap_or_else(|| panic!("missing namespace {name}"))
}

fn syms(fe: &FrontEnd<'_, '_>, names: &[&str]) -> Vec<Symbol> {
    names.iter().map(|n| fe.ast.symbols().intern(n)).collect()
}

/// Core enumerator-shadow shapes in an unedited session (`NsCounterfactual::NONE`)
/// at compat 19 and 22, pinned side by side against the unscoped
/// namespace-scope enumerator control (`namespace legacy { enum U { a = 4 }; }`):
/// - same-namespace scoped enum (`using E::a;`),
/// - class-scope scoped and unscoped enums (`using S::E::a;`, `using S::a;`,
///   `using S::U::a;`),
/// - external-namespace scoped enum (`using ext::E::a;`),
/// - `using enum` of external and class-scope enums (`using enum ext::E;`,
///   `using enum S::E;`, `using enum S::U;`),
/// - controls that must remain byte-identical: unscoped ns-scope enumerator
///   directly and through `using ext::a;`, and namespace-member shadow `B::x`.
#[test]
#[allow(clippy::too_many_lines, reason = "pins all four core shapes against unscoped controls")]
fn wp5578_core_enumerator_shadows_match_unscoped_control() {
    let ctrl = "namespace legacy { enum U { a = 4 }; }\nint main() { return legacy::a; }\n";
    let cases = [
        (
            "same_ns_scoped",
            "namespace legacy { enum class E { a = 4 }; using E::a; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "class_scoped",
            "struct S { enum class E { a = 4 }; };\n\
             namespace legacy { using S::E::a; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "class_unscoped_Sa",
            "struct S { enum U { a = 4 }; };\n\
             namespace legacy { using S::a; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "class_unscoped_SUa",
            "struct S { enum U { a = 4 }; };\n\
             namespace legacy { using S::U::a; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "ext_scoped",
            "namespace ext { enum class E { a = 4 }; }\n\
             namespace legacy { using ext::E::a; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "using_enum_ext",
            "namespace ext { enum class E { a = 4 }; }\n\
             namespace legacy { using enum ext::E; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "using_enum_class_scoped",
            "struct S { enum class E { a = 4 }; };\n\
             namespace legacy { using enum S::E; }\n\
             int main() { return static_cast<int>(legacy::a); }\n",
            "legacy::a",
            "legacy::",
        ),
        (
            "using_enum_class_unscoped",
            "struct S { enum U { a = 4 }; };\n\
             namespace legacy { using enum S::U; }\n\
             int main() { return legacy::a; }\n",
            "legacy::a",
            "legacy::",
        ),
    ];

    let ctrl_sources = Sources::new("", ctrl);
    for compat in ["19", "22"] {
        let mut ctrl_rap0 = None;
        let mut ctrl_rap1_u = None;
        let mut ctrl_rap1_r = None;
        ctrl_sources.check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let legacy = ns_primary(fe, "legacy");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let a = ref_in(fe, ctrl, "legacy::a", "legacy::", RefRole::Expr);
            let leg = ref_in(fe, ctrl, "legacy::a", "", RefRole::Nns);
            assert_eq!(sess.projected_ref_owner(a), Ok(NsRef::Real(legacy)));
            assert_eq!(sess.projected_ref_owner(leg), Ok(NsRef::Real(ast.tu)));
            assert_eq!(projected_respell_target(&sess, a, 0), Ok(NsRef::Real(legacy)));
            assert_eq!(projected_respell_target(&sess, a, 1), Ok(NsRef::Real(legacy)));
            ctrl_rap0 = Some(respell_admissible_projected(&sess, a, 0, false));
            ctrl_rap1_u = Some(respell_admissible_projected(&sess, a, 1, false).map(|v| {
                v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
            }));
            ctrl_rap1_r = Some(respell_admissible_projected(&sess, a, 1, true).map(|v| {
                v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
            }));
            assert_eq!(ctrl_rap0, Some(Err(R::QualifierUnstable)));
            assert_eq!(ctrl_rap1_u, Some(Ok(vec!["legacy".to_owned()])));
            assert_eq!(ctrl_rap1_r, Some(Ok(vec!["legacy".to_owned()])));
        });

        for (label, src, needle, prefix) in cases {
            let sources = Sources::new("", src);
            sources.check_with_args(compat, TARGET_ARGS_20, |fe| {
                let ast = fe.ast;
                let legacy = ns_primary(fe, "legacy");
                let sess = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let a = ref_in(fe, src, needle, prefix, RefRole::Expr);
                let leg = ref_in(fe, src, needle, "", RefRole::Nns);
                assert_eq!(
                    sess.projected_ref_owner(a),
                    Ok(NsRef::Real(legacy)),
                    "c{compat} {label} projected_ref_owner"
                );
                assert_eq!(
                    sess.projected_ref_owner(leg),
                    Ok(NsRef::Real(ast.tu)),
                    "c{compat} {label} Nns row stays TU"
                );
                assert_eq!(
                    projected_respell_target(&sess, a, 0),
                    Ok(NsRef::Real(legacy)),
                    "c{compat} {label} prt0"
                );
                assert_eq!(
                    projected_respell_target(&sess, a, 1),
                    Ok(NsRef::Real(legacy)),
                    "c{compat} {label} prt1"
                );
                assert_eq!(
                    respell_admissible_projected(&sess, a, 0, false),
                    ctrl_rap0.clone().unwrap(),
                    "c{compat} {label} rap0 matches control"
                );
                let rap1_u = respell_admissible_projected(&sess, a, 1, false).map(|v| {
                    v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
                });
                let rap1_r = respell_admissible_projected(&sess, a, 1, true).map(|v| {
                    v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
                });
                assert_eq!(rap1_u, ctrl_rap1_u.clone().unwrap(), "c{compat} {label} rap1_u");
                assert_eq!(rap1_r, ctrl_rap1_r.clone().unwrap(), "c{compat} {label} rap1_r");

                // `projected_owner(UsingShadow)` stays `NotNamespaceMember` (decl-level query unchanged).
                let shadow = ast
                    .decls
                    .ids()
                    .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingShadow)
                    .expect("UsingShadow");
                assert_eq!(
                    sess.projected_owner(shadow),
                    Err(R::NotNamespaceMember),
                    "c{compat} {label} projected_owner(shadow) unchanged"
                );
            });
        }

        // Controls whose targets ARE namespace members: must keep returning target's namespace.
        let ns_member_controls = concat!(
            "namespace ext { enum U { a = 4 }; }\n",
            "namespace legacy { using ext::a; }\n",
            "namespace A { int x = 1; }\n",
            "namespace B { using A::x; }\n",
            "int main() { return legacy::a + B::x; }\n",
        );
        let ns_ctrl = Sources::new("", ns_member_controls);
        ns_ctrl.check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let ext = ns_primary(fe, "ext");
            let ns_a = ns_primary(fe, "A");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let leg_a = ref_in(fe, ns_member_controls, "legacy::a", "legacy::", RefRole::Expr);
            let b_x = ref_in(fe, ns_member_controls, "B::x", "B::", RefRole::Expr);
            assert_eq!(sess.projected_ref_owner(leg_a), Ok(NsRef::Real(ext)));
            assert_eq!(sess.projected_ref_owner(b_x), Ok(NsRef::Real(ns_a)));
            assert_eq!(
                respell_admissible_projected(&sess, b_x, 1, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&sess, leg_a, 1, false),
                Err(R::QualifierUnstable)
            );
        });
    }
}

/// Shape table pinned side by side against unscoped / plain-member controls:
/// rooted `::legacy::a`, unqualified `a` inside `legacy`, unqualified `a` via
/// block `using namespace legacy;`, qualified `outer::a` via namespace
/// `using namespace legacy;`, inline namespace `v1`, translation-unit scope
/// `::b` / `b`, and redeclared `using E::a;` + `using enum E;` across openings.
#[test]
#[allow(clippy::too_many_lines, reason = "pins shape table against side-by-side controls")]
fn wp5578_shape_table_inline_tu_and_redeclared_match_controls() {
    let using_src = concat!(
        "namespace legacy { enum class E { a = 4 }; using E::a; int f1() { return static_cast<int>(a); } }\n",
        "int f2() { return static_cast<int>(::legacy::a); }\n",
        "int f3() { using namespace legacy; return static_cast<int>(a); }\n",
        "namespace outer { using namespace legacy; }\n",
        "int f4() { return static_cast<int>(outer::a); }\n",
        "namespace inl { enum class IE { u = 5 }; inline namespace v1 { using IE::u; int plain = 1; } }\n",
        "int f5() { return static_cast<int>(inl::u) + static_cast<int>(inl::v1::u) + inl::plain + inl::v1::plain; }\n",
        "enum class GE { b = 6 };\n",
        "using GE::b;\n",
        "int f6() { return static_cast<int>(::b) + static_cast<int>(b); }\n",
        "namespace red { enum class RE { r = 7 }; using RE::r; using RE::r; }\n",
        "namespace red { using enum RE; }\n",
        "int f7() { return static_cast<int>(red::r); }\n",
        "namespace anon_u { enum class AE { a = 8 }; namespace { using AE::a; int plain = 1; } }\n",
        "namespace anon_e { enum class AE { a = 8 }; namespace { using enum AE; int plain = 1; } }\n",
        "namespace link_u { enum class LE { a = 9 }; extern \"C++\" { using LE::a; int plain = 1; } }\n",
        "namespace link_e { enum class LE { a = 9 }; extern \"C++\" { using enum LE; int plain = 1; } }\n",
        "int f8() {\n",
        "  return static_cast<int>(anon_u::a) + anon_u::plain\n",
        "       + static_cast<int>(anon_e::a) + anon_e::plain\n",
        "       + static_cast<int>(link_u::a) + link_u::plain\n",
        "       + static_cast<int>(link_e::a) + link_e::plain;\n",
        "}\n",
    );
    let ctrl_src = concat!(
        "namespace legacy { enum U { a = 4 }; int f1() { return a; } }\n",
        "int f2() { return ::legacy::a; }\n",
        "int f3() { using namespace legacy; return a; }\n",
        "namespace outer { using namespace legacy; }\n",
        "int f4() { return outer::a; }\n",
        "namespace inl { inline namespace v1 { enum IU { u = 5 }; int plain = 1; } }\n",
        "int f5() { return inl::u + inl::v1::u + inl::plain + inl::v1::plain; }\n",
        "enum GU { b = 6 };\n",
        "int f6() { return ::b + b; }\n",
    );
    let using_sources = Sources::new("", using_src);
    let ctrl_sources = Sources::new("", ctrl_src);
    for compat in ["19", "22"] {
        let mut ctrl_ans = Vec::new();
        ctrl_sources.check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let legacy = ns_primary(fe, "legacy");
            let v1 = ns_primary(fe, "v1");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let rows = [
                (
                    "unqual_inside",
                    ref_in(fe, ctrl_src, "return a; } }", "return ", RefRole::Expr),
                    legacy,
                ),
                (
                    "rooted",
                    ref_in(fe, ctrl_src, "::legacy::a", "::legacy::", RefRole::Expr),
                    legacy,
                ),
                (
                    "block_udir",
                    ref_in(
                        fe,
                        ctrl_src,
                        "using namespace legacy; return a;",
                        "using namespace legacy; return ",
                        RefRole::Expr,
                    ),
                    legacy,
                ),
                ("outer_udir", ref_in(fe, ctrl_src, "outer::a", "outer::", RefRole::Expr), legacy),
                ("inl_outer", ref_in(fe, ctrl_src, "inl::u", "inl::", RefRole::Expr), v1),
                ("inl_v1", ref_in(fe, ctrl_src, "inl::v1::u", "inl::v1::", RefRole::Expr), v1),
                ("tu_rooted", ref_in(fe, ctrl_src, "::b +", "::", RefRole::Expr), ast.tu),
                ("tu_unqual", ref_in(fe, ctrl_src, "::b + b;", "::b + ", RefRole::Expr), ast.tu),
            ];
            for (name, id, expected_ns) in rows {
                assert_eq!(
                    sess.projected_ref_owner(id),
                    Ok(NsRef::Real(expected_ns)),
                    "ctrl {name}"
                );
                let fmt_res = |r: Result<Vec<Symbol>, R>| {
                    r.map(|v| {
                        v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
                    })
                };
                ctrl_ans.push((
                    name,
                    fmt_res(respell_admissible_projected(&sess, id, 0, false)),
                    fmt_res(respell_admissible_projected(&sess, id, 1, false)),
                    fmt_res(respell_admissible_projected(&sess, id, 1, true)),
                ));
            }
        });

        using_sources.check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let legacy = ns_primary(fe, "legacy");
            let v1 = ns_primary(fe, "v1");
            let red = ns_primary(fe, "red");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let rows = [
                (
                    "unqual_inside",
                    ref_in(
                        fe,
                        using_src,
                        "static_cast<int>(a); } }",
                        "static_cast<int>(",
                        RefRole::Expr,
                    ),
                    legacy,
                ),
                (
                    "rooted",
                    ref_in(fe, using_src, "::legacy::a", "::legacy::", RefRole::Expr),
                    legacy,
                ),
                (
                    "block_udir",
                    ref_in(
                        fe,
                        using_src,
                        "using namespace legacy; return static_cast<int>(a);",
                        "using namespace legacy; return static_cast<int>(",
                        RefRole::Expr,
                    ),
                    legacy,
                ),
                ("outer_udir", ref_in(fe, using_src, "outer::a", "outer::", RefRole::Expr), legacy),
                ("inl_outer", ref_in(fe, using_src, "inl::u", "inl::", RefRole::Expr), v1),
                ("inl_v1", ref_in(fe, using_src, "inl::v1::u", "inl::v1::", RefRole::Expr), v1),
                ("tu_rooted", ref_in(fe, using_src, "::b)", "::", RefRole::Expr), ast.tu),
                (
                    "tu_unqual",
                    ref_in(
                        fe,
                        using_src,
                        "+ static_cast<int>(b);",
                        "+ static_cast<int>(",
                        RefRole::Expr,
                    ),
                    ast.tu,
                ),
            ];
            for ((name, id, expected_ns), (ctrl_name, c0, c1u, c1r)) in
                rows.into_iter().zip(&ctrl_ans)
            {
                assert_eq!(name, *ctrl_name);
                assert_eq!(
                    sess.projected_ref_owner(id),
                    Ok(NsRef::Real(expected_ns)),
                    "c{compat} {name} pro"
                );
                let fmt_res = |r: Result<Vec<Symbol>, R>| {
                    r.map(|v| {
                        v.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>()
                    })
                };
                assert_eq!(
                    fmt_res(respell_admissible_projected(&sess, id, 0, false)),
                    *c0,
                    "c{compat} {name} rap0 matches control"
                );
                assert_eq!(
                    fmt_res(respell_admissible_projected(&sess, id, 1, false)),
                    *c1u,
                    "c{compat} {name} rap1_u matches control"
                );
                assert_eq!(
                    fmt_res(respell_admissible_projected(&sess, id, 1, true)),
                    *c1r,
                    "c{compat} {name} rap1_r matches control"
                );
            }
            // Plain member of inline namespace v1 answers identically to the enumerator shadow.
            let plain_outer = ref_in(fe, using_src, "inl::plain", "inl::", RefRole::Expr);
            let plain_v1 = ref_in(fe, using_src, "inl::v1::plain", "inl::v1::", RefRole::Expr);
            assert_eq!(sess.projected_ref_owner(plain_outer), Ok(NsRef::Real(v1)));
            assert_eq!(sess.projected_ref_owner(plain_v1), Ok(NsRef::Real(v1)));
            // Redeclared `using RE::r; using RE::r;` + `using enum RE;` across openings.
            let red_r = ref_in(fe, using_src, "red::r", "red::", RefRole::Expr);
            assert_eq!(sess.projected_ref_owner(red_r), Ok(NsRef::Real(red)));
            assert_eq!(
                respell_admissible_projected(&sess, red_r, 1, false),
                Ok(syms(fe, &["red"]))
            );

            // Unnamed namespace (`using` and `using enum` twins) vs plain member in same unnamed ns.
            let anon_using_a = ref_in(fe, using_src, "anon_u::a", "anon_u::", RefRole::Expr);
            let anon_using_plain =
                ref_in(fe, using_src, "anon_u::plain", "anon_u::", RefRole::Expr);
            let anon_enum_a = ref_in(fe, using_src, "anon_e::a", "anon_e::", RefRole::Expr);
            let anon_enum_plain = ref_in(fe, using_src, "anon_e::plain", "anon_e::", RefRole::Expr);
            let anon_using_ns =
                sess.projected_ref_owner(anon_using_plain).expect("anon_u plain owner");
            let anon_enum_ns =
                sess.projected_ref_owner(anon_enum_plain).expect("anon_e plain owner");
            assert_ne!(anon_using_ns, NsRef::Real(ns_primary(fe, "anon_u")));
            assert_ne!(anon_enum_ns, NsRef::Real(ns_primary(fe, "anon_e")));
            assert_eq!(
                sess.projected_ref_owner(anon_using_a),
                Ok(anon_using_ns),
                "c{compat} anon_u::a"
            );
            assert_eq!(
                sess.projected_ref_owner(anon_enum_a),
                Ok(anon_enum_ns),
                "c{compat} anon_e::a"
            );
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&sess, anon_using_a, 1, rooted),
                    respell_admissible_projected(&sess, anon_using_plain, 1, rooted),
                    "c{compat} anon_u rap1 rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&sess, anon_enum_a, 1, rooted),
                    respell_admissible_projected(&sess, anon_enum_plain, 1, rooted),
                    "c{compat} anon_e rap1 rooted={rooted}"
                );
            }

            // Linkage block `extern "C++"` (`using` and `using enum` twins) vs plain member.
            let link_using_ns = ns_primary(fe, "link_u");
            let link_enum_ns = ns_primary(fe, "link_e");
            let link_using_a = ref_in(fe, using_src, "link_u::a", "link_u::", RefRole::Expr);
            let link_using_plain =
                ref_in(fe, using_src, "link_u::plain", "link_u::", RefRole::Expr);
            let link_enum_a = ref_in(fe, using_src, "link_e::a", "link_e::", RefRole::Expr);
            let link_enum_plain = ref_in(fe, using_src, "link_e::plain", "link_e::", RefRole::Expr);
            assert_eq!(sess.projected_ref_owner(link_using_plain), Ok(NsRef::Real(link_using_ns)));
            assert_eq!(sess.projected_ref_owner(link_using_a), Ok(NsRef::Real(link_using_ns)));
            assert_eq!(sess.projected_ref_owner(link_enum_plain), Ok(NsRef::Real(link_enum_ns)));
            assert_eq!(sess.projected_ref_owner(link_enum_a), Ok(NsRef::Real(link_enum_ns)));
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&sess, link_using_a, 1, rooted),
                    respell_admissible_projected(&sess, link_using_plain, 1, rooted),
                    "c{compat} link_u rap1 rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&sess, link_enum_a, 1, rooted),
                    respell_admissible_projected(&sess, link_enum_plain, 1, rooted),
                    "c{compat} link_e rap1 rooted={rooted}"
                );
            }
        });
    }
}

/// Disagreeing routes (`QualifierUnstable`), direct-plus-udir inside the same
/// namespace, using-declaration declared after the use (same opening and
/// another opening), and non-namespace-scope / direct-`UsingDecl` refusals
/// (`NotNamespaceMember`).
#[test]
#[allow(clippy::too_many_lines, reason = "pins disagreeing routes, ordering, and non-ns refusals")]
fn wp5578_disagreeing_routes_ordering_and_non_namespace_refusals() {
    let disagree_src = concat!(
        "namespace legacy {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p { using E::a; }\n",
        "  namespace q { using E::a; }\n",
        "  using namespace p;\n",
        "  using namespace q;\n",
        "}\n",
        "int f_qual() { return static_cast<int>(legacy::a); }\n",
        "namespace p2 { using legacy::E::a; }\n",
        "namespace q2 { using legacy::E::a; }\n",
        "int f_unqual() { using namespace p2; using namespace q2; return static_cast<int>(a); }\n",
    );
    let direct_plus_udir = concat!(
        "namespace legacy {\n",
        "  enum class E { a = 4 };\n",
        "  using E::a;\n",
        "  namespace p { using E::a; }\n",
        "  using namespace p;\n",
        "  int f_unqual() { return static_cast<int>(a); }\n",
        "}\n",
        "int f_qual() { return static_cast<int>(legacy::a); }\n",
    );
    let after_use_src = concat!(
        "namespace same_op {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p { using E::a; }\n",
        "  using namespace p;\n",
        "  int f_unqual() { return static_cast<int>(a); }\n",
        "  int f_qual() { return static_cast<int>(same_op::a); }\n",
        "  using E::a;\n",
        "}\n",
        "namespace other_op {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p2 { using E::a; }\n",
        "  using namespace p2;\n",
        "  int f_unqual() { return static_cast<int>(a); }\n",
        "  int f_qual() { return static_cast<int>(other_op::a); }\n",
        "}\n",
        "namespace other_op { using E::a; }\n",
    );
    let non_ns_src = concat!(
        "namespace ext { enum class E { a = 4 }; }\n",
        "struct S { enum U { b = 5 }; static int sm() { return 1; } };\n",
        "namespace legacy { using ext::E::a; using S::b; using enum ext::E; }\n",
        "struct C { using ext::E::a; static int g() { return static_cast<int>(a); } };\n",
        "struct D : S { using S::sm; };\n",
        "int f_cls() { return static_cast<int>(C::a) + D::sm(); }\n",
        "int f_blk1() { using ext::E::a; return static_cast<int>(a); }\n",
        "int f_blk2() { using enum ext::E; return static_cast<int>(a); }\n",
    );

    for compat in ["19", "22"] {
        Sources::new("", disagree_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let q_a = ref_in(fe, disagree_src, "legacy::a", "legacy::", RefRole::Expr);
            let u_a = ref_in(
                fe,
                disagree_src,
                "using namespace q2; return static_cast<int>(a);",
                "using namespace q2; return static_cast<int>(",
                RefRole::Expr,
            );
            assert_eq!(ast.written_refs.routes(q_a).len(), 2);
            assert_eq!(ast.written_refs.routes(u_a).len(), 2);
            for (label, id) in [("qual", q_a), ("unqual", u_a)] {
                assert_eq!(
                    sess.projected_ref_owner(id),
                    Err(R::QualifierUnstable),
                    "c{compat} disagreeing {label} must refuse QualifierUnstable"
                );
                assert_eq!(
                    projected_respell_target(&sess, id, 1),
                    Err(R::QualifierUnstable),
                    "c{compat} disagreeing {label} prt"
                );
                assert_eq!(
                    respell_admissible_projected(&sess, id, 1, false),
                    Err(R::QualifierUnstable),
                    "c{compat} disagreeing {label} rap"
                );
            }
        });

        Sources::new("", direct_plus_udir).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let legacy = ns_primary(fe, "legacy");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let u_a = ref_in(
                fe,
                direct_plus_udir,
                "static_cast<int>(a)",
                "static_cast<int>(",
                RefRole::Expr,
            );
            let q_a = ref_in(fe, direct_plus_udir, "legacy::a", "legacy::", RefRole::Expr);
            // Unqualified `a` inside `legacy` records both direct `legacy` and udir `p` routes -> QualifierUnstable.
            let u_routes = ast.written_refs.routes(u_a);
            assert_eq!(u_routes.len(), 2, "c{compat} unqual direct+udir has 2 routes");
            assert!(
                u_routes.iter().any(|r| matches!(r.kind, RouteKind::Ordinary { udir: None, .. }))
            );
            assert!(
                u_routes
                    .iter()
                    .any(|r| matches!(r.kind, RouteKind::Ordinary { udir: Some(_), .. }))
            );
            assert_eq!(sess.projected_ref_owner(u_a), Err(R::QualifierUnstable));
            // Qualified `legacy::a` stops at direct member `legacy` -> Ok(Real(legacy)).
            assert_eq!(ast.written_refs.routes(q_a).len(), 1);
            assert_eq!(sess.projected_ref_owner(q_a), Ok(NsRef::Real(legacy)));
        });

        Sources::new("", after_use_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let p = ns_primary(fe, "p");
            let p2 = ns_primary(fe, "p2");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let s_u = ref_in(fe, after_use_src, "int f_unqual() { return static_cast<int>(a); }\n  int f_qual() { return static_cast<int>(same_op::a);", "int f_unqual() { return static_cast<int>(", RefRole::Expr);
            let s_q = ref_in(fe, after_use_src, "same_op::a", "same_op::", RefRole::Expr);
            let o_u = ref_in(fe, after_use_src, "int f_unqual() { return static_cast<int>(a); }\n  int f_qual() { return static_cast<int>(other_op::a);", "int f_unqual() { return static_cast<int>(", RefRole::Expr);
            let o_q = ref_in(fe, after_use_src, "other_op::a", "other_op::", RefRole::Expr);
            assert_eq!(sess.projected_ref_owner(s_u), Ok(NsRef::Real(p)));
            assert_eq!(sess.projected_ref_owner(s_q), Ok(NsRef::Real(p)));
            assert_eq!(sess.projected_ref_owner(o_u), Ok(NsRef::Real(p2)));
            assert_eq!(sess.projected_ref_owner(o_q), Ok(NsRef::Real(p2)));
        });

        Sources::new("", non_ns_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let ext = ns_primary(fe, "ext");
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let direct_ext =
                ref_in(fe, non_ns_src, "using ext::E::a;", "using ext::E::", RefRole::UsingDecl);
            let direct_cls = ref_in(fe, non_ns_src, "using S::b;", "using S::", RefRole::UsingDecl);
            let using_enum_e = ref_in(
                fe,
                non_ns_src,
                "using enum ext::E;",
                "using enum ext::",
                RefRole::UsingDecl,
            );
            let c_a = ref_in(fe, non_ns_src, "C::a", "C::", RefRole::Expr);
            let c_g_a = ref_in(
                fe,
                non_ns_src,
                "g() { return static_cast<int>(a); }",
                "g() { return static_cast<int>(",
                RefRole::Expr,
            );
            let d_sm = ref_in(fe, non_ns_src, "D::sm()", "D::", RefRole::Expr);
            let blk1_a = ref_in(
                fe,
                non_ns_src,
                "f_blk1() { using ext::E::a; return static_cast<int>(a); }",
                "f_blk1() { using ext::E::a; return static_cast<int>(",
                RefRole::Expr,
            );
            let blk2_a = ref_in(
                fe,
                non_ns_src,
                "f_blk2() { using enum ext::E; return static_cast<int>(a); }",
                "f_blk2() { using enum ext::E; return static_cast<int>(",
                RefRole::Expr,
            );

            // `using enum ext::E;` names `ext::E` -> Ok(Real(ext)) unchanged.
            assert_eq!(sess.projected_ref_owner(using_enum_e), Ok(NsRef::Real(ext)));
            for (label, id) in [
                ("direct_ext", direct_ext),
                ("direct_cls", direct_cls),
                ("C::a", c_a),
                ("C::g a", c_g_a),
                ("D::sm", d_sm),
                ("blk1 a", blk1_a),
                ("blk2 a", blk2_a),
            ] {
                assert_eq!(
                    sess.projected_ref_owner(id),
                    Err(R::NotNamespaceMember),
                    "c{compat} {label} must stay NotNamespaceMember"
                );
            }
        });
    }
}

/// Chained namespace-scope and block-scope `using`-declarations (including
/// `RefRole::UsingDecl` rows + `respell_admissible` pins + mixed-shadow
/// refusal) and `-std=c++17` scoped-enumerator extension rows at compat 19/22.
#[test]
#[allow(clippy::too_many_lines, reason = "pins chains, UsingDecl rows, mixed shadows, and C++17")]
fn wp5578_chains_using_decl_rows_and_cpp17_extension() {
    let chain_enum = concat!(
        "namespace legacy {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p { using enum E; }\n",
        "  using p::a;\n",
        "}\n",
        "int f_ns() { return static_cast<int>(legacy::a); }\n",
        "int f_blk() { using legacy::p::a; return static_cast<int>(a); }\n",
    );
    let chain_udecl = concat!(
        "namespace legacy {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p { using E::a; }\n",
        "  using p::a;\n",
        "}\n",
        "int f_ns() { return static_cast<int>(legacy::a); }\n",
        "int f_blk() { using legacy::p::a; return static_cast<int>(a); }\n",
    );
    let mixed_chain = concat!(
        "namespace legacy {\n",
        "  enum class E { a = 4 };\n",
        "  namespace p { using E::a; struct a {}; }\n",
        "  using p::a;\n",
        "}\n",
    );
    let cpp17_same = "namespace legacy { enum class E { a = 4 }; using E::a; }\n\
                      int main() { return static_cast<int>(legacy::a); }\n";
    let cpp17_ext = "namespace ext { enum class E { a = 4 }; }\n\
                     namespace legacy { using ext::E::a; }\n\
                     int main() { return static_cast<int>(legacy::a); }\n";

    for compat in ["19", "22"] {
        for (label, src) in [("chain_using_enum", chain_enum), ("chain_using_decl", chain_udecl)] {
            Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
                let ast = fe.ast;
                let legacy = ns_primary(fe, "legacy");
                let p = ns_primary(fe, "p");
                let sess = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let leg_a = ref_in(fe, src, "legacy::a", "legacy::", RefRole::Expr);
                let ns_using_p_a = ref_in(fe, src, "using p::a;", "using p::", RefRole::UsingDecl);
                let blk_using_p_a =
                    ref_in(fe, src, "using legacy::p::a;", "using legacy::p::", RefRole::UsingDecl);
                let blk_a = ref_in(
                    fe,
                    src,
                    "using legacy::p::a; return static_cast<int>(a);",
                    "using legacy::p::a; return static_cast<int>(",
                    RefRole::Expr,
                );

                assert_eq!(sess.projected_ref_owner(leg_a), Ok(NsRef::Real(legacy)), "{label}");
                assert_eq!(sess.projected_ref_owner(ns_using_p_a), Ok(NsRef::Real(p)), "{label}");
                assert_eq!(sess.projected_ref_owner(blk_using_p_a), Ok(NsRef::Real(p)), "{label}");
                // Block-scope `a` finds the block-scope shadow -> must stay NotNamespaceMember.
                assert_eq!(
                    sess.projected_ref_owner(blk_a),
                    Err(R::NotNamespaceMember),
                    "c{compat} {label} block-scope chain use must refuse"
                );
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&sess, ns_using_p_a, 1, NsRef::Real(p), rooted),
                        Ok(syms(fe, &["legacy", "p"])),
                        "c{compat} {label} ns_using_p_a respell_admissible rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&sess, ns_using_p_a, 1, rooted),
                        Ok(syms(fe, &["legacy", "p"])),
                        "c{compat} {label} ns_using_p_a rap rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible(&sess, blk_using_p_a, 2, NsRef::Real(p), rooted),
                        Ok(syms(fe, &["legacy", "p"])),
                        "c{compat} {label} blk_using_p_a respell_admissible rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&sess, blk_using_p_a, 2, rooted),
                        Ok(syms(fe, &["legacy", "p"])),
                        "c{compat} {label} blk_using_p_a rap rooted={rooted}"
                    );
                }
            });
        }

        // Mixed shadow (`enum class E { a }` + `struct a {}`) fails closed (`QualifierUnstable`).
        Sources::new("", mixed_chain).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let sess =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let using_p_a = ref_in(fe, mixed_chain, "using p::a;", "using p::", RefRole::UsingDecl);
            assert_eq!(sess.projected_ref_owner(using_p_a), Err(R::QualifierUnstable));
        });

        // C++17 extension rows (`using E::a;` and `using ext::E::a;`).
        for (label, src) in [("cpp17_same", cpp17_same), ("cpp17_ext", cpp17_ext)] {
            Sources::new("", src).check_with_args(compat, TARGET_ARGS_17, |fe| {
                let ast = fe.ast;
                let legacy = ns_primary(fe, "legacy");
                let sess = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let a = ref_in(fe, src, "legacy::a", "legacy::", RefRole::Expr);
                assert_eq!(
                    sess.projected_ref_owner(a),
                    Ok(NsRef::Real(legacy)),
                    "c{compat} {label}"
                );
                assert_eq!(
                    respell_admissible_projected(&sess, a, 1, false),
                    Ok(syms(fe, &["legacy"])),
                    "c{compat} {label} rap1"
                );
            });
        }
    }
}

/// Moved sessions (unmoved `using` while another namespace moves, retained
/// opening in a split session) and the split-session macro-argument in-place
/// path (`in_place.rs:try_macro_arg_respell`):
/// - On main, `WRAP(legacy::a)` with a retained `using E::a;` refused with
///   `NotNamespaceMember` at `try_macro_arg_respell`; now
///   `split.projected_ref_owner` returns `Ok(Real(legacy))`,
///   `try_macro_arg_respell` returns `Ok(None)`, and
///   `verify_macro_body_ref_as_written` fails closed with `NoEvidence`,
///   matching a retained namespace-member `using other::a;` control (while the
///   direct unscoped `enum U { a = 4 };` control certifies `Ok` with zero
///   macro-argument edits and compiles/runs under clang 19 and 22).
/// - Moving both openings (moving `using E::a;` into `mason`) likewise refuses
///   `NoEvidence`.
#[test]
#[allow(clippy::too_many_lines, reason = "pins moved/split sessions and in-place macro arg path")]
fn wp5578_moved_sessions_and_split_macro_argument_in_place() {
    let ext_move_src = concat!(
        "namespace ext { enum class E { a = 4 }; }\n",
        "namespace legacy { using ext::E::a; }\n",
        "namespace legacy { int keep() { return 1; } }\n",
        "int f() { return static_cast<int>(legacy::a) + legacy::keep(); }\n",
    );
    for compat in ["19", "22"] {
        Sources::new("", ext_move_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let ext = ns_primary(fe, "ext");
            let legacy = ns_primary(fe, "legacy");
            let acme_sym = ast.symbols().intern("acme");
            let acme = [acme_sym];
            let cf = NsCounterfactual { rename_ns: &[(ext, &acme)], ..NsCounterfactual::NONE };
            let rename_ext = RequalSession::new(ast, fe.sm, pp, &cf);
            let leg_nns = ref_in(fe, ext_move_src, "legacy::a", "", RefRole::Nns);
            let leg_a = ref_in(fe, ext_move_src, "legacy::a", "legacy::", RefRole::Expr);
            assert_eq!(rename_ext.projected_ref_owner(leg_a), Ok(NsRef::Real(legacy)));

            let ops: Vec<_> = ast
                .namespace_defs()
                .filter(|d| {
                    ast.decls
                        .get(d.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "legacy")
                })
                .map(|d| d.decl)
                .collect();
            let split_retain_using =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[ops[1]], acme_sym, &[])
                    .unwrap();
            assert_eq!(split_retain_using.projected_ref_owner(leg_nns), Ok(NsRef::Real(legacy)));
            assert_eq!(split_retain_using.projected_ref_owner(leg_a), Ok(NsRef::Real(legacy)));
        });

        // In-place macro-argument path (`in_place.rs:try_macro_arg_respell`):
        // - Unscoped `enum U { a = 4 };` control certifies `Ok` with zero arg edits
        //   (edited code compiles and runs under clang 19 and 22).
        // - Retained `using E::a;` previously refused with `NotNamespaceMember` at
        //   `try_macro_arg_respell` (`split.projected_ref_owner(a)`); now
        //   `projected_ref_owner` returns `Ok(Real(legacy))`, `try_macro_arg_respell`
        //   returns `Ok(None)`, and `verify_macro_body_ref_as_written` fails closed
        //   with `NoEvidence` (matching a retained namespace-member `using other::a;`
        //   control, since split lookup does not model `UsingShadow`s in a split
        //   namespace). Moving BOTH openings likewise refuses `NoEvidence`.
        let using_h = concat!(
            "namespace legacy { enum class E { a = 4 }; using E::a; }\n",
            "#define WRAP(V) namespace legacy { struct S { int get(); }; inline int v() { return static_cast<int>(V); } }\n",
            "WRAP(legacy::a)\n",
        );
        let using_ns_member_h = concat!(
            "namespace other { constexpr int a = 4; }\n",
            "namespace legacy { using other::a; }\n",
            "#define WRAP(V) namespace legacy { struct S { int get(); }; inline int v() { return static_cast<int>(V); } }\n",
            "WRAP(legacy::a)\n",
        );
        let ctrl_h = concat!(
            "namespace legacy { enum U { a = 4 }; }\n",
            "#define WRAP(V) namespace legacy { struct S { int get(); }; inline int v() { return static_cast<int>(V); } }\n",
            "WRAP(legacy::a)\n",
        );
        let main_cpp = "#include \"h.h\"\nusing namespace legacy;\nint S::get() { return v(); }\n";

        // Unscoped control certifies and compiles/runs with clang 19 and 22.
        {
            let headers = [("h.h", ctrl_h)];
            let all_files = [("h.h", ctrl_h), ("main.cpp", main_cpp)];
            let sources = multi_file_sources(&headers, main_cpp);
            let mut applied = None;
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let sess = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let ops = root_openings_in(fe, "h.h", "legacy");
                assert_eq!(ops.len(), 2);
                let mason = ast.symbols().intern("mason");
                let term = row(fe, main_cpp, "S::get");
                let fix = respell_member_declarator_in_place(
                    &sess,
                    term,
                    &[ops[1]],
                    mason,
                    MemberDeclaratorForm::Unrooted,
                )
                .unwrap_or_else(|e| panic!("c{compat} ctrl_unscoped: {e:?}"));
                assert_eq!(fix.declarator.namespace_prefix, [mason]);
                assert_eq!(fix.renamed_headers.len(), 1);
                assert!(fix.macro_argument_edits.is_empty());
                applied = Some(apply_edits(
                    fe,
                    &all_files,
                    "legacy",
                    "mason",
                    MemberDeclaratorForm::Unrooted,
                    &fix,
                ));
            });
            let edited = applied.unwrap();
            assert!(edited["h.h"].contains("namespace mason { struct S"));
            assert!(edited["h.h"].contains("WRAP(legacy::a)"));
            assert!(edited["main.cpp"].contains("int mason::S::get()"));
            run_edited_with_clang(
                compat,
                &headers,
                &edited,
                "int main() { return mason::S{}.get() == 4 ? 0 : 1; }\n",
                None,
            );
        }

        // Retained `using E::a;` matches retained `using other::a;` (`Err(NoEvidence)`
        // from `verify_macro_body_ref_as_written`, no longer `Err(NotNamespaceMember)`),
        // and moving both openings likewise refuses `Err(NoEvidence)`.
        for (label, h) in [("using_scoped", using_h), ("ctrl_using_ns_member", using_ns_member_h)] {
            let headers = [("h.h", h)];
            let sources = multi_file_sources(&headers, main_cpp);
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let sess = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let ops = root_openings_in(fe, "h.h", "legacy");
                let mason = ast.symbols().intern("mason");
                let term = row(fe, main_cpp, "S::get");
                assert_eq!(
                    respell_member_declarator_in_place(
                        &sess,
                        term,
                        &[ops[1]],
                        mason,
                        MemberDeclaratorForm::Unrooted,
                    ),
                    Err(R::NoEvidence),
                    "c{compat} {label} retained shadow refuses NoEvidence at verify_macro_body_ref_as_written"
                );
                assert_eq!(
                    respell_member_declarator_in_place(
                        &sess,
                        term,
                        &ops,
                        mason,
                        MemberDeclaratorForm::Unrooted,
                    ),
                    Err(R::NoEvidence),
                    "c{compat} {label} moving both openings refuses NoEvidence"
                );
            });
        }
    }
}

#[test]
fn wp5578_removed_or_moved_using_declaration_follows_edited_view() {
    let src = "\
namespace ext { enum class E { a = 4 }; }
namespace legacy { using ext::E::a; int f(); }
int use() { return int(legacy::a) + legacy::f(); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = NsRef::Real(ns_primary(fe, "legacy"));
            let u = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Using).unwrap();
            let f =
                ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Function).unwrap();
            let a_row = ref_in(fe, src, "legacy::a", "legacy::", RefRole::Expr);
            let f_row = ref_in(fe, src, "legacy::f", "legacy::", RefRole::Expr);

            // Removing the using-declaration refuses NotNamespaceMember (same as removing f).
            let rem_u = [(legacy, u)];
            let del = NsCounterfactual { remove: &rem_u, ..NsCounterfactual::NONE };
            let del_sess = RequalSession::new(ast, fe.sm, pp, &del);
            assert_eq!(
                del_sess.projected_ref_owner(a_row),
                Err(R::NotNamespaceMember),
                "c{compat} removed using-decl must refuse"
            );
            assert_eq!(
                projected_respell_target(&del_sess, a_row, 1),
                Err(R::NotNamespaceMember),
                "c{compat} removed using-decl respell target must refuse"
            );

            // Moving the using-declaration with remove + add + placements follows the new
            // namespace, matching a function moved in the same session.
            let nn = [NewNs {
                parent: NsRef::Real(ast.tu),
                name: ast.symbols().intern("mason"),
                inline: false,
            }];
            let rem_both = [(legacy, u), (legacy, f)];
            let add_both = [(NsRef::New(0), u), (NsRef::New(0), f)];
            let mv = NsCounterfactual {
                new_ns: &nn,
                remove: &rem_both,
                add: &add_both,
                ..NsCounterfactual::NONE
            };
            let to = at(fe, src, "int use", 0);
            let pl = [(u, to), (f, to)];
            let mv_sess = RequalSession::with_placements(ast, fe.sm, pp, &mv, &pl).unwrap();
            assert_eq!(
                mv_sess.projected_ref_owner(f_row),
                Ok(NsRef::New(0)),
                "c{compat} moved function control"
            );
            assert_eq!(
                mv_sess.projected_ref_owner(a_row),
                Ok(NsRef::New(0)),
                "c{compat} moved using-decl must follow new namespace"
            );

            // Adding the using-declaration elsewhere without removing it from `legacy`
            // spans two namespaces and refuses QualifierUnstable.
            let add_only = [(NsRef::New(0), u)];
            let split_cf =
                NsCounterfactual { new_ns: &nn, add: &add_only, ..NsCounterfactual::NONE };
            let split_pl = [(u, to)];
            let split_sess =
                RequalSession::with_placements(ast, fe.sm, pp, &split_cf, &split_pl).unwrap();
            assert_eq!(
                split_sess.projected_ref_owner(a_row),
                Err(R::QualifierUnstable),
                "c{compat} duplicated using-decl across namespaces must refuse QualifierUnstable"
            );
        });
    }

    // Redeclared using-declaration: removing only one keeps `legacy`, removing both refuses.
    let redecl_src = "\
namespace ext { enum class E { a = 4 }; }
namespace legacy { using ext::E::a; using ext::E::a; }
int use() { return int(legacy::a); }
";
    for compat in ["19", "22"] {
        Sources::new("", redecl_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = NsRef::Real(ns_primary(fe, "legacy"));
            let usings: Vec<DeclId> =
                ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Using).collect();
            assert_eq!(usings.len(), 2);
            let a_row = ref_in(fe, redecl_src, "legacy::a", "legacy::", RefRole::Expr);

            let rem_one = [(legacy, usings[0])];
            let cf_one = NsCounterfactual { remove: &rem_one, ..NsCounterfactual::NONE };
            assert_eq!(
                RequalSession::new(ast, fe.sm, pp, &cf_one).projected_ref_owner(a_row),
                Ok(legacy),
                "c{compat} one redeclaration left keeps legacy"
            );

            let rem_all = [(legacy, usings[0]), (legacy, usings[1])];
            let cf_all = NsCounterfactual { remove: &rem_all, ..NsCounterfactual::NONE };
            assert_eq!(
                RequalSession::new(ast, fe.sm, pp, &cf_all).projected_ref_owner(a_row),
                Err(R::NotNamespaceMember),
                "c{compat} removing every redeclaration refuses"
            );
        });
    }
}

#[test]
fn wp5578_removed_or_moved_tu_using_declaration_and_chain_follow_edited_view() {
    // Translation-unit scope and through a chain: removing `using E::a;` at TU scope
    // refuses `::a`, the own row `using ::a;` in `q`, and `q::a`.
    let tu_chain_src = "\
enum class E { a = 4 };
using E::a;
namespace q { using ::a; }
int use() { return int(::a) + int(q::a); }
";
    for compat in ["19", "22"] {
        Sources::new("", tu_chain_src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let u_tu = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Using
                        && ast.decls.get(d).ctx() == Some(ast.tu)
                })
                .unwrap();
            let row_tu_a = ref_in(fe, tu_chain_src, "::a)", "::", RefRole::Expr);
            let row_own = ref_in(fe, tu_chain_src, "using ::a;", "using ::", RefRole::UsingDecl);
            let row_q_a = ref_in(fe, tu_chain_src, "q::a)", "q::", RefRole::Expr);

            let rem = [(tu, u_tu)];
            let del = NsCounterfactual { remove: &rem, ..NsCounterfactual::NONE };
            let sess = RequalSession::new(ast, fe.sm, pp, &del);
            assert_eq!(
                sess.projected_ref_owner(row_tu_a),
                Err(R::NotNamespaceMember),
                "c{compat} removed TU using-decl refuses ::a"
            );
            assert_eq!(
                sess.projected_ref_owner(row_own),
                Err(R::NotNamespaceMember),
                "c{compat} removed TU using-decl refuses own row using ::a"
            );
            assert_eq!(
                sess.projected_ref_owner(row_q_a),
                Err(R::NotNamespaceMember),
                "c{compat} removed TU using-decl refuses chained q::a"
            );

            // Moving the TU using-declaration to a new namespace `mason` moves `::a` and
            // `using ::a;` to `mason`.
            let nn = [NewNs {
                parent: NsRef::Real(ast.tu),
                name: ast.symbols().intern("mason"),
                inline: false,
            }];
            let add = [(NsRef::New(0), u_tu)];
            let mv =
                NsCounterfactual { new_ns: &nn, remove: &rem, add: &add, ..NsCounterfactual::NONE };
            let to = at(fe, tu_chain_src, "namespace q", 0);
            let pl = [(u_tu, to)];
            let mv_sess = RequalSession::with_placements(ast, fe.sm, pp, &mv, &pl).unwrap();
            assert_eq!(mv_sess.projected_ref_owner(row_tu_a), Ok(NsRef::New(0)));
            assert_eq!(mv_sess.projected_ref_owner(row_own), Ok(NsRef::New(0)));
        });
    }
}

#[test]
fn wp5578_removed_unscoped_enumerator_keeps_no_owner_through_using_declaration() {
    let src = "\
namespace ext { enum U { a = 4 }; }
namespace p { using ext::a; }
int use() { return p::a + ext::a; }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let ext = NsRef::Real(ns_primary(fe, "ext"));
            let find_kind =
                |k: DeclKind| ast.decls.ids().find(|&d| ast.decls.get(d).kind() == k).unwrap();
            let rem = [(ext, find_kind(DeclKind::Enum)), (ext, find_kind(DeclKind::EnumConstant))];
            let del = NsCounterfactual { remove: &rem, ..NsCounterfactual::NONE };
            let sess = RequalSession::new(ast, fe.sm, pp, &del);
            assert_eq!(
                sess.projected_ref_owner(ref_in(fe, src, "+ ext::a", "+ ext::", RefRole::Expr)),
                Err(R::NotNamespaceMember),
                "c{compat} removed unscoped enumerator direct use refuses"
            );
            assert_eq!(
                sess.projected_ref_owner(ref_in(fe, src, "p::a", "p::", RefRole::Expr)),
                Err(R::NotNamespaceMember),
                "c{compat} removed unscoped enumerator through using-decl must refuse"
            );
        });
    }
}

#[test]
fn wp5578_moved_session_chained_own_using_decl_row_follows_moved_namespace() {
    let src = "\
enum class E { a = 4 };
namespace p { using E::a; }
namespace q { using p::a; }
int use() { return int(q::a) + int(p::a); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let p_primary = ns_primary(fe, "p");
            let own_row = ref_in(fe, src, "using p::a;", "using p::", RefRole::UsingDecl);
            let prefix_row = ref_in(fe, src, "using p::a;", "using ", RefRole::Nns);

            // Rename session: `p` renamed to `acme`.
            let acme = [ast.symbols().intern("acme")];
            let renames = [(p_primary, &acme[..])];
            let cf = NsCounterfactual { rename_ns: &renames, ..NsCounterfactual::NONE };
            let sess = RequalSession::new(ast, fe.sm, pp, &cf);
            assert_eq!(
                sess.projected_ref_owner(own_row),
                Ok(NsRef::Real(p_primary)),
                "c{compat} renamed p: chained own using-decl row follows p"
            );
            assert_eq!(
                sess.projected_ref_owner(prefix_row),
                Ok(NsRef::Real(ast.tu)),
                "c{compat} renamed p: non-split Nns prefix row names namespace p owned by TU"
            );

            // Opening-split session: `p`'s opening moved to `mason`.
            let p_open = opening(fe, "main.cpp", "p");
            let mason = ast.symbols().intern("mason");
            let split_sess =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[p_open], mason, &[])
                    .unwrap();
            assert_eq!(
                split_sess.projected_ref_owner(own_row),
                Ok(NsRef::New(0)),
                "c{compat} split p: chained own using-decl row follows mason"
            );
            assert_eq!(
                split_sess.projected_ref_owner(prefix_row),
                Ok(NsRef::New(0)),
                "c{compat} split p: chained Nns prefix row follows mason"
            );
        });
    }
}

#[test]
fn wp5578_removed_overload_set_in_template_refuses_not_namespace_member() {
    let src = "\
namespace ext { int f(int); int f(char); }
namespace p { using ext::f; }
template <class T> int g(T t) { return p::f(t); }
int use() { return g(1); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let ext_primary = ns_primary(fe, "ext");
            let ext = NsRef::Real(ext_primary);
            let fs: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Function
                        && ast
                            .decls
                            .get(d)
                            .ctx()
                            .is_some_and(|c| ast.primary_context(c) == ext_primary)
                })
                .collect();
            assert_eq!(fs.len(), 2);
            let rem = [(ext, fs[0]), (ext, fs[1])];
            let del = NsCounterfactual { remove: &rem, ..NsCounterfactual::NONE };
            let sess = RequalSession::new(ast, fe.sm, pp, &del);
            let f_row = ref_in(fe, src, "p::f(t)", "p::", RefRole::Expr);
            assert_eq!(
                sess.projected_ref_owner(f_row),
                Err(R::NotNamespaceMember),
                "c{compat} removed overload set through using-decl in template must refuse"
            );
        });
    }
}

#[test]
fn wp5578_two_routes_to_unmoved_namespace_member_shadows_keep_target_owner() {
    let var_src = "\
namespace ext { constexpr int a = 4; }
namespace legacy {
  namespace p { using ext::a; }
  namespace q { using ext::a; }
  using namespace p;
  using namespace q;
  static_assert(int(a) == 4);
}
static_assert(int(legacy::a) == 4);
";
    let enum_src = "\
namespace ext { enum U { a = 4 }; }
namespace legacy {
  namespace p { using ext::a; }
  namespace q { using ext::a; }
  using namespace p;
  using namespace q;
  static_assert(int(a) == 4);
}
static_assert(int(legacy::a) == 4);
";
    for (label, src) in [("var", var_src), ("unscoped_enum", enum_src)] {
        for compat in ["19", "22"] {
            Sources::new("", src).check_with_args(compat, TARGET_ARGS_20, |fe| {
                let ext = NsRef::Real(ns_primary(fe, "ext"));
                let sess = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                assert_eq!(
                    sess.projected_ref_owner(ref_in(fe, src, "int(a)", "int(", RefRole::Expr)),
                    Ok(ext),
                    "c{compat} {label} unqualified a keeps ext"
                );
                assert_eq!(
                    sess.projected_ref_owner(ref_in(
                        fe,
                        src,
                        "legacy::a",
                        "legacy::",
                        RefRole::Expr
                    )),
                    Ok(ext),
                    "c{compat} {label} qualified legacy::a keeps ext"
                );
            });
        }
    }
}
