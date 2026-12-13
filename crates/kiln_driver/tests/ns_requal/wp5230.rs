//! WP-5230: `using`-declarations naming `operator-function-id`s and
//! `literal-operator-id`s (`[namespace.udecl]/1, /7-8`, `[over.oper]`,
//! `[lex.digraph]`, `[over.literal]`, `[basic.stc.dynamic]`, `[lex.phases]`,
//! KM-3).
//!
//! A namespace-qualified `RefRole::UsingDecl` whose terminal is an
//! `operator-function-id` or `literal-operator-id` — written directly in file
//! text or expanded from a macro replacement list or argument — retains its
//! terminal tokens verbatim, looks up the recorded typed `DeclName`, and
//! certifies only when the post-edit overload set equals the complete pre-edit
//! overload set (`after == before`). Class-member operator and conversion
//! `using`-declarators, split/lost/gained overload sets, conflicting
//! destination declarations, trivia inside the operator terminal, and
//! macro-constructed or pasted terminals stay refused.

use std::process::Command;

use kiln_ast::names::OverloadedOperator;
use kiln_driver::{LandingReason, placement_certificate, respell_admissible_projected};
use kiln_pp::Place;

use super::*;

fn clang_run(path: &Path, compat: u8) {
    let exe = path.with_extension(format!("c{compat}.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args(["-std=c++20"]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(
        result.status.success(),
        "{compiler} failed on {}:\n{}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} runtime failed for {}: {status}", path.display());
}

/// Returns every row of `role` whose first token is spelled at byte `offset`
/// of the main file (macro body or argument), ordered by received location.
fn spelled_rows(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> Vec<WrittenRefId> {
    let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == role
                && !r.range.lo.is_file()
                && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at
        })
        .map(|(id, r)| (r.range.lo, id))
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, id)| id).collect()
}

fn find(src: &str, needle: &str) -> usize {
    src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"))
}

fn rename_legacy_to_mason(ast: &Ast) -> [Symbol; 1] {
    [ast.symbols().intern("mason")]
}

/// Exact repro: macro-expanded `ENABLE()` in `namespace legacy` and plain
/// `using ::legacy::detail::operator~;` in `namespace external`, rehoming
/// `legacy::detail` under `mason`, plus split-session and prefix `Nns` checks
/// (`[namespace.udecl]/1`, `[over.oper]`, KM-3).
#[test]
#[allow(clippy::too_many_lines, reason = "checks plain, macro, split, NNS, and clang 19/22 parity")]
fn repro_macro_and_plain_operator_using_decl_certify() {
    let src = concat!(
        "namespace legacy::detail {\n",
        "  enum class E : unsigned { One = 1, Two = 2 };\n",
        "  constexpr E operator~(E e) { return static_cast<E>(~static_cast<unsigned>(e) & 3u); }\n",
        "}\n",
        "#define ENABLE() using ::legacy::detail::operator~\n",
        "namespace legacy { ENABLE(); }\n",
        "namespace external { using ::legacy::detail::operator~; }\n",
    );
    let scratch = Scratch::new();
    for compat in [19, 22] {
        let file = scratch.write(&format!("wp5230-repro-c{compat}.cpp"), src);
        let edited = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let detail = ns(ast, &["legacy", "detail"]);
            let target_path = rename_legacy_to_mason(ast);
            let cf =
                NsCounterfactual { rename_ns: &[(legacy, &target_path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let id_session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let macro_op_off = find(src, "ENABLE() using ::legacy::detail::operator~")
                + "ENABLE() using ::legacy::detail::".len();
            let [macro_row] = spelled_rows(fe, macro_op_off, RefRole::UsingDecl)[..] else {
                panic!("expected one macro UsingDecl row");
            };
            let plain_op_off = find(src, "namespace external { using ::legacy::detail::operator~;")
                + "namespace external { using ::legacy::detail::".len();
            let plain_row = row(fe, plain_op_off, RefRole::UsingDecl);

            for (label, id) in [("macro", macro_row), ("plain", plain_row)] {
                let rooted = respell_admissible(&session, id, 2, NsRef::Real(detail), true)
                    .unwrap_or_else(|e| panic!("c{compat} {label} rooted: {e:?}"));
                assert_eq!(spell(ast, &rooted, true), "::mason::detail::", "c{compat} {label}");

                let unrooted = respell_admissible(&session, id, 2, NsRef::Real(detail), false)
                    .unwrap_or_else(|e| panic!("c{compat} {label} unrooted: {e:?}"));
                assert_eq!(spell(ast, &unrooted, false), "mason::detail::", "c{compat} {label}");

                let proj_rooted = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label} projected rooted: {e:?}"));
                assert_eq!(
                    spell(ast, &proj_rooted, true),
                    "::mason::detail::",
                    "c{compat} {label}"
                );

                let proj_unrooted = respell_admissible_projected(&session, id, 2, false)
                    .unwrap_or_else(|e| panic!("c{compat} {label} projected unrooted: {e:?}"));
                assert_eq!(
                    spell(ast, &proj_unrooted, false),
                    "mason::detail::",
                    "c{compat} {label}"
                );

                // Unchanged spelling refuses after `detail` moves, certifies in identity session.
                assert_eq!(
                    respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} {label} unchanged after move"
                );
                assert_eq!(
                    respell_admissible(&id_session, id, 0, NsRef::Real(ast.tu), false),
                    Ok(Vec::new()),
                    "c{compat} {label} unchanged identity"
                );
                // `requal_admissible` refuses declarative rows.
                assert_eq!(
                    requal_admissible(&session, id, NsRef::Real(detail), true),
                    Err(RequalReason::DeclarativeRow),
                    "c{compat} {label} requal"
                );
            }

            // Placement certificate on macro expansion: exact Body site, 1 landing, admissible.
            let cert = placement_certificate(&session, macro_row, 2, NsRef::Real(detail), true)
                .expect("placement certificate for macro operator using-decl");
            assert!(matches!(cert.site.place, Place::Body { .. }), "{cert:?}");
            assert_eq!(cert.landings.len(), 1, "{cert:?}");
            assert_eq!(cert.admissible(), Ok(()), "{cert:?}");

            // `RefRole::Nns` prefix rows (`detail`) on both plain and macro sites.
            let macro_detail_off = find(src, "ENABLE() using ::legacy::detail::operator~")
                + "ENABLE() using ::legacy::".len();
            let [macro_detail_nns] = spelled_rows(fe, macro_detail_off, RefRole::Nns)[..] else {
                panic!("expected one macro detail Nns row");
            };
            let plain_detail_off =
                find(src, "namespace external { using ::legacy::detail::operator~;")
                    + "namespace external { using ::legacy::".len();
            let plain_detail_nns = row(fe, plain_detail_off, RefRole::Nns);
            for (label, nns) in [("macro-nns", macro_detail_nns), ("plain-nns", plain_detail_nns)] {
                let path = respell_admissible_projected(&session, nns, 1, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::", "c{compat} {label}");
            }

            // In-place split session moving the `legacy::detail` opening to `mason`.
            let mason_sym = ast.symbols().intern("mason");
            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[detail],
                mason_sym,
                &[],
            )
            .expect("split session");
            let mason_new =
                split.projected_owner(detail).expect("projected parent of detail in split");
            for (label, id) in [("split-macro", macro_row), ("split-plain", plain_row)] {
                let path = respell_admissible_projected(&split, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::", "c{compat} {label}");
                let partial = respell_admissible(&split, id, 1, mason_new, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label} partial: {e:?}"));
                assert_eq!(spell(ast, &partial, true), "::mason::", "c{compat} {label} partial");
                assert_eq!(
                    respell_admissible(&split, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} {label} unchanged in split"
                );
            }
            for (label, nns) in
                [("split-macro-nns", macro_detail_nns), ("split-plain-nns", plain_detail_nns)]
            {
                assert_eq!(
                    respell_admissible(&split, nns, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} {label} unchanged in split"
                );
            }

            let plain_legacy_off =
                find(src, "namespace external { using ::legacy::detail::operator~;")
                    + "namespace external { using ::".len();
            let plain_legacy_nns = row(fe, plain_legacy_off, RefRole::Nns);
            assert_eq!(
                respell_admissible(&split, plain_legacy_nns, 0, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable),
                "c{compat} retained legacy prefix must refuse when operator~ moved"
            );

            src.replace("namespace legacy::detail", "namespace mason::detail")
                .replace("::legacy::detail::", "::mason::detail::")
        });

        let runtime = format!(
            "{edited}\nint main() {{\n  \
             using mason::detail::E;\n  \
             if (static_cast<unsigned>(legacy::operator~(E::One)) != 2u) return 1;\n  \
             if (static_cast<unsigned>(external::operator~(E::Two)) != 1u) return 2;\n  \
             return 0;\n}}\n"
        );
        let edited_file = scratch.write(&format!("wp5230-repro-edited-c{compat}.cpp"), &runtime);
        parse_at_compat(&edited_file, &runtime, compat, |_, _, _| {});
        clang_run(&edited_file, compat);
    }
}

/// Full seven-operator bitmask macro (`operator~`, `operator|`, `operator&`,
/// `operator^`, `operator|=`, `operator&=`, `operator^=`) plus a
/// `using`-declarator list (`[namespace.udecl]/1`, `[over.oper]`, KM-3).
#[test]
fn seven_bitmask_operators_macro_and_using_declarator_list() {
    let src = concat!(
        "namespace legacy::detail {\n",
        "  enum class Flags : unsigned { None = 0, A = 1, B = 2, C = 4 };\n",
        "  constexpr Flags operator~(Flags x) { return static_cast<Flags>(~static_cast<unsigned>(x) & 7u); }\n",
        "  constexpr Flags operator|(Flags a, Flags b) { return static_cast<Flags>(static_cast<unsigned>(a) | static_cast<unsigned>(b)); }\n",
        "  constexpr Flags operator&(Flags a, Flags b) { return static_cast<Flags>(static_cast<unsigned>(a) & static_cast<unsigned>(b)); }\n",
        "  constexpr Flags operator^(Flags a, Flags b) { return static_cast<Flags>(static_cast<unsigned>(a) ^ static_cast<unsigned>(b)); }\n",
        "  constexpr Flags &operator|=(Flags &a, Flags b) { a = a | b; return a; }\n",
        "  constexpr Flags &operator&=(Flags &a, Flags b) { a = a & b; return a; }\n",
        "  constexpr Flags &operator^=(Flags &a, Flags b) { a = a ^ b; return a; }\n",
        "}\n",
        "#define ENABLE_BITMASK() \\\n",
        "  using ::legacy::detail::operator~; \\\n",
        "  using ::legacy::detail::operator|; \\\n",
        "  using ::legacy::detail::operator&; \\\n",
        "  using ::legacy::detail::operator^; \\\n",
        "  using ::legacy::detail::operator|=; \\\n",
        "  using ::legacy::detail::operator&=; \\\n",
        "  using ::legacy::detail::operator^=\n",
        "namespace legacy { ENABLE_BITMASK(); }\n",
        "namespace external { using ::legacy::detail::operator~, ::legacy::detail::operator|; }\n",
    );
    let macro_ops = [
        "using ::legacy::detail::operator~;",
        "using ::legacy::detail::operator|;",
        "using ::legacy::detail::operator&;",
        "using ::legacy::detail::operator^;",
        "using ::legacy::detail::operator|=;",
        "using ::legacy::detail::operator&=;",
        "using ::legacy::detail::operator^=",
    ];
    let scratch = Scratch::new();
    for compat in [19, 22] {
        let file = scratch.write(&format!("wp5230-bitmask7-c{compat}.cpp"), src);
        let edited = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let detail = ns(ast, &["legacy", "detail"]);
            let target_path = rename_legacy_to_mason(ast);
            let cf =
                NsCounterfactual { rename_ns: &[(legacy, &target_path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            for needle in macro_ops {
                let off = find(src, needle) + "using ::legacy::detail::".len();
                let [id] = spelled_rows(fe, off, RefRole::UsingDecl)[..] else {
                    panic!("expected one macro UsingDecl row for {needle}");
                };
                let cert = placement_certificate(&session, id, 2, NsRef::Real(detail), true)
                    .unwrap_or_else(|e| panic!("c{compat} cert {needle}: {e:?}"));
                assert_eq!(cert.landings.len(), 1, "c{compat} {needle}");
                assert_eq!(cert.admissible(), Ok(()), "c{compat} {needle}");

                let path = respell_admissible(&session, id, 2, NsRef::Real(detail), true)
                    .unwrap_or_else(|e| panic!("c{compat} respell {needle}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::", "c{compat} {needle}");

                let proj = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} projected {needle}: {e:?}"));
                assert_eq!(spell(ast, &proj, true), "::mason::detail::", "c{compat} {needle}");
            }

            // Both items in the `using`-declarator list in `namespace external`.
            let list_base = find(
                src,
                "namespace external { using ::legacy::detail::operator~, ::legacy::detail::operator|;",
            );
            let first_op = row(
                fe,
                list_base + "namespace external { using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            let second_op = row(
                fe,
                list_base
                    + "namespace external { using ::legacy::detail::operator~, ::legacy::detail::"
                        .len(),
                RefRole::UsingDecl,
            );
            for (label, id) in [("list-0", first_op), ("list-1", second_op)] {
                let path = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::", "c{compat} {label}");
            }

            src.replace("namespace legacy::detail", "namespace mason::detail")
                .replace("::legacy::detail::", "::mason::detail::")
        });

        let runtime = format!(
            "{edited}\nint main() {{\n  \
             using mason::detail::Flags;\n  \
             Flags f = legacy::operator|(Flags::A, Flags::B);\n  \
             f = legacy::operator&(f, Flags::A);\n  \
             f = legacy::operator^(f, Flags::C);\n  \
             legacy::operator|=(f, Flags::B);\n  \
             legacy::operator&=(f, Flags::A);\n  \
             legacy::operator^=(f, Flags::C);\n  \
             Flags inv = legacy::operator~(f);\n  \
             Flags ext = external::operator|(external::operator~(Flags::A), Flags::A);\n  \
             return (static_cast<unsigned>(inv) == 2u && static_cast<unsigned>(ext) == 7u) ? 0 : 1;\n}}\n"
        );
        let edited_file = scratch.write(&format!("wp5230-bitmask7-edited-c{compat}.cpp"), &runtime);
        parse_at_compat(&edited_file, &runtime, compat, |_, _, _| {});
        clang_run(&edited_file, compat);
    }
}

/// Diverse operator spellings (spaces, alternative tokens, digraphs,
/// multi-token global `operator new[]`/`delete[]`, literal operators
/// `operator""_km` / `operator "" _m`, namespace alias, block-scope `using`,
/// and macro-argument `using`) keep their terminal bytes verbatim
/// (`[over.oper]`, `[lex.digraph]`, `[over.literal]`, `[basic.stc.dynamic]`).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks operator, alternative-token, digraph, literal, global, and clang 19/22 parity"
)]
fn diverse_operator_and_literal_operator_forms() {
    let src = concat!(
        "struct GlobalTag { int v; };\n",
        "constexpr GlobalTag operator+(GlobalTag a, GlobalTag b) { return {a.v + b.v}; }\n",
        "void *operator new(decltype(sizeof(0)), GlobalTag) { return nullptr; }\n",
        "void operator delete(void *, GlobalTag) noexcept {}\n",
        "void *operator new[](decltype(sizeof(0)), GlobalTag) { return nullptr; }\n",
        "void operator delete[](void *, GlobalTag) noexcept {}\n",
        "namespace legacy::detail {\n",
        "  enum class E : unsigned { One = 1, Two = 2 };\n",
        "  constexpr E operator~(E e) { return static_cast<E>(~static_cast<unsigned>(e) & 3u); }\n",
        "  constexpr E operator|(E a, E b) { return static_cast<E>(static_cast<unsigned>(a) | static_cast<unsigned>(b)); }\n",
        "  constexpr E operator&(E a, E b) { return static_cast<E>(static_cast<unsigned>(a) & static_cast<unsigned>(b)); }\n",
        "  constexpr E operator^(E a, E b) { return static_cast<E>(static_cast<unsigned>(a) ^ static_cast<unsigned>(b)); }\n",
        "  constexpr E &operator|=(E &a, E b) { a = a | b; return a; }\n",
        "  constexpr E &operator&=(E &a, E b) { a = a & b; return a; }\n",
        "  constexpr E &operator^=(E &a, E b) { a = a ^ b; return a; }\n",
        "  struct S { int v; };\n",
        "  constexpr S operator+(S a, S b) { return {a.v + b.v}; }\n",
        "  constexpr int operator<=>(S a, S b) { return a.v - b.v; }\n",
        "  constexpr S operator->*(S a, int d) { return {a.v + d}; }\n",
        "  constexpr unsigned long long operator\"\"_km(unsigned long long v) { return v * 1000; }\n",
        "  constexpr unsigned long long operator \"\" _m(unsigned long long v) { return v; }\n",
        "}\n",
        "#define WRAP(X) X\n",
        "#define MACRO_ALT() using ::legacy::detail::operator compl; using ::legacy::detail::operator\"\"_km\n",
        "namespace external {\n",
        "  using ::legacy::detail::operator ~;\n",
        "  using ::legacy::detail::operator compl;\n",
        "  using ::legacy::detail::operator bitor;\n",
        "  using ::legacy::detail::operator bitand;\n",
        "  using ::legacy::detail::operator xor;\n",
        "  using ::legacy::detail::operator or_eq;\n",
        "  using ::legacy::detail::operator and_eq;\n",
        "  using ::legacy::detail::operator xor_eq;\n",
        "  using ::legacy::detail::operator+;\n",
        "  using ::legacy::detail::operator<=>;\n",
        "  using ::legacy::detail::operator->*;\n",
        "  using ::legacy::detail::operator\"\"_km;\n",
        "  using ::legacy::detail::operator \"\" _m;\n",
        "  using ::operator+;\n",
        "  using ::operator new;\n",
        "  using ::operator delete;\n",
        "  using ::operator new[];\n",
        "  using ::operator delete[];\n",
        "  using ::operator new<::>;\n",
        "}\n",
        "namespace wrapped {\n",
        "  WRAP(using ::legacy::detail::operator ~;)\n",
        "  MACRO_ALT();\n",
        "}\n",
        "namespace via_alias {\n",
        "  namespace D = ::legacy::detail;\n",
        "  using D::operator~;\n",
        "}\n",
        "constexpr unsigned block_check(::legacy::detail::E e) {\n",
        "  using ::legacy::detail::operator~;\n",
        "  return static_cast<unsigned>(~e);\n",
        "}\n",
    );
    let plain_needles = [
        "using ::legacy::detail::operator ~;",
        "using ::legacy::detail::operator compl;",
        "using ::legacy::detail::operator bitor;",
        "using ::legacy::detail::operator bitand;",
        "using ::legacy::detail::operator xor;",
        "using ::legacy::detail::operator or_eq;",
        "using ::legacy::detail::operator and_eq;",
        "using ::legacy::detail::operator xor_eq;",
        "using ::legacy::detail::operator+;",
        "using ::legacy::detail::operator<=>;",
        "using ::legacy::detail::operator->*;",
        "using ::legacy::detail::operator\"\"_km;",
        "using ::legacy::detail::operator \"\" _m;",
    ];
    let global_needles = [
        "using ::operator new;",
        "using ::operator delete;",
        "using ::operator new[];",
        "using ::operator delete[];",
        "using ::operator new<::>;",
    ];
    let scratch = Scratch::new();
    for compat in [19, 22] {
        let file = scratch.write(&format!("wp5230-diverse-c{compat}.cpp"), src);
        let edited = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let detail = ns(ast, &["legacy", "detail"]);
            let target_path = rename_legacy_to_mason(ast);
            let cf =
                NsCounterfactual { rename_ns: &[(legacy, &target_path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let id_session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let external_base = find(src, "namespace external {\n");
            for needle in plain_needles {
                let off = external_base
                    + src[external_base..]
                        .find(needle)
                        .unwrap_or_else(|| panic!("missing {needle}"))
                    + "using ::legacy::detail::".len();
                let id = row(fe, off, RefRole::UsingDecl);
                let path = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {needle}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::", "c{compat} {needle}");
            }

            // Explicit global-namespace `using ::operator+;` (`QualLink::Global`) certifies.
            let global_plus_off = external_base
                + src[external_base..].find("using ::operator+;").unwrap()
                + "using ::".len();
            let global_plus = row(fe, global_plus_off, RefRole::UsingDecl);
            assert_eq!(
                respell_admissible(&id_session, global_plus, 0, NsRef::Real(ast.tu), false),
                Ok(Vec::new()),
                "c{compat} using ::operator+; keep-as-written"
            );
            assert_eq!(
                respell_admissible(&id_session, global_plus, 0, NsRef::Real(ast.tu), true),
                Ok(Vec::new()),
                "c{compat} using ::operator+; explicit rooted TU"
            );
            assert_eq!(
                respell_admissible(&session, global_plus, 0, NsRef::Real(detail), true),
                Err(RequalReason::QualifierUnstable),
                "c{compat} using ::operator+; wrong target"
            );

            // Global `operator new` / `delete` / `new[]` / `delete[]` / `new<::>` pass terminal
            // parsing (not `UnsupportedForm`) and fail closed with `NoEvidence` because their
            // global overload set includes implicit predeclared allocation/deallocation
            // functions without a source location (`[basic.stc.dynamic.general]/2`).
            for needle in global_needles {
                let off =
                    external_base + src[external_base..].find(needle).unwrap() + "using ::".len();
                let id = row(fe, off, RefRole::UsingDecl);
                assert_eq!(
                    respell_admissible(&id_session, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::NoEvidence),
                    "c{compat} {needle} implicit builtin fail-closed"
                );
            }

            // Macro-argument and macro-body alternative-token / literal-operator forms.
            let wrap_off = find(src, "WRAP(using ::legacy::detail::operator ~;)")
                + "WRAP(using ::legacy::detail::".len();
            let [wrap_id] = spelled_rows(fe, wrap_off, RefRole::UsingDecl)[..] else {
                panic!("expected one WRAP UsingDecl row");
            };
            let cert = placement_certificate(&session, wrap_id, 2, NsRef::Real(detail), true)
                .expect("WRAP placement certificate");
            assert!(matches!(cert.site.place, Place::Arg { .. }), "{cert:?}");
            assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
            let path = respell_admissible_projected(&session, wrap_id, 2, true).unwrap();
            assert_eq!(spell(ast, &path, true), "::mason::detail::");

            for needle in [
                "MACRO_ALT() using ::legacy::detail::operator compl;",
                "using ::legacy::detail::operator\"\"_km\n",
            ] {
                let off = find(src, needle) + needle.find("operator").unwrap();
                let [id] = spelled_rows(fe, off, RefRole::UsingDecl)[..] else {
                    panic!("expected one MACRO_ALT row for {needle:?}");
                };
                let path = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {needle:?}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::");
            }

            // Namespace-alias qualified `using D::operator~;`.
            let alias_off = find(src, "using D::operator~;") + "using D::".len();
            let alias_id = row(fe, alias_off, RefRole::UsingDecl);
            let alias_path = respell_admissible_projected(&session, alias_id, 1, true).unwrap();
            assert_eq!(spell(ast, &alias_path, true), "::mason::detail::");

            // Block-scope `using ::legacy::detail::operator~;`.
            let block_off = find(src, "block_check")
                + src[find(src, "block_check")..]
                    .find("using ::legacy::detail::operator~;")
                    .unwrap()
                + "using ::legacy::detail::".len();
            let block_id = row(fe, block_off, RefRole::UsingDecl);
            let block_path = respell_admissible_projected(&session, block_id, 2, true).unwrap();
            assert_eq!(spell(ast, &block_path, true), "::mason::detail::");

            src.replace("namespace legacy::detail", "namespace mason::detail")
                .replace("::legacy::detail::", "::mason::detail::")
                .replace("::legacy::detail;", "::mason::detail;")
                .replace("using D::operator~;", "using ::mason::detail::operator~;")
        });

        let runtime = format!(
            "{edited}\nint main() {{\n  \
             using mason::detail::E;\n  \
             using mason::detail::S;\n  \
             if (static_cast<unsigned>(external::operator~(E::One)) != 2u) return 1;\n  \
             if (static_cast<unsigned>(external::operator|(E::One, E::Two)) != 3u) return 2;\n  \
             if (external::operator+(S{{2}}, S{{3}}).v != 5) return 3;\n  \
             if (external::operator<=>(S{{5}}, S{{2}}) != 3) return 4;\n  \
             if (external::operator->*(S{{4}}, 6).v != 10) return 5;\n  \
             if (external::operator\"\"_km(2) != 2000) return 6;\n  \
             if (external::operator \"\" _m(7) != 7) return 7;\n  \
             if (static_cast<unsigned>(wrapped::operator~(E::One)) != 2u) return 8;\n  \
             if (wrapped::operator\"\"_km(3) != 3000) return 9;\n  \
             if (static_cast<unsigned>(via_alias::operator~(E::Two)) != 1u) return 10;\n  \
             if (block_check(E::One) != 2u) return 11;\n  \
             return 0;\n}}\n"
        );
        let edited_file = scratch.write(&format!("wp5230-diverse-edited-c{compat}.cpp"), &runtime);
        parse_at_compat(&edited_file, &runtime, compat, |_, _, _| {});
        clang_run(&edited_file, compat);
    }
}

/// Whole-overload-set semantics (`[namespace.udecl]/1`): splitting an overload
/// set across namespaces, losing an overload, gaining an overload in the
/// destination namespace, or colliding with a conflicting signature in the
/// destination/enclosing namespace all refuse, while a non-conflicting
/// distinct overload in the enclosing namespace still certifies.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks split, lost, gained, and conflicting overload sets plus clang 19/22 control"
)]
fn split_and_changed_overload_sets_refuse() {
    // 1. Split overload set in an in-place split session: opening 1 moves to
    // `mason::detail`, opening 2 stays in `legacy::detail`.
    let split_src = concat!(
        "namespace legacy::detail {\n",
        "  enum class E1 { A = 1 };\n",
        "  constexpr E1 operator~(E1 e) { return e; }\n",
        "}\n",
        "namespace legacy::detail {\n",
        "  enum class E2 { B = 2 };\n",
        "  constexpr E2 operator~(E2 e) { return e; }\n",
        "}\n",
        "#define ENABLE() using ::legacy::detail::operator~\n",
        "namespace legacy { ENABLE(); }\n",
        "namespace external { using ::legacy::detail::operator~; }\n",
    );

    // 2. Counterfactual lost / gained / conflicting overloads and enclosing-ns control.
    let cf_src = concat!(
        "namespace legacy::detail {\n",
        "  enum class E1 : unsigned { A = 1 };\n",
        "  enum class E2 : unsigned { B = 2 };\n",
        "  constexpr E1 operator~(E1 e) { return e; }\n",
        "  constexpr E2 operator~(E2 e) { return e; }\n",
        "}\n",
        "namespace single::detail {\n",
        "  enum class S1 : unsigned { A = 1 };\n",
        "  constexpr ::single::detail::S1 operator~(::single::detail::S1 e) { return e; }\n",
        "}\n",
        "namespace dest_extra {\n",
        "  enum class Extra : unsigned { X = 1 };\n",
        "  constexpr Extra operator~(Extra e) { return e; }\n",
        "  /*PASTE_EXTRA*/\n",
        "}\n",
        "namespace dest_conflict {\n",
        "  constexpr single::detail::S1 operator~(single::detail::S1 e) { return e; }\n",
        "  /*PASTE_CONFLICT*/\n",
        "}\n",
        "namespace dest_clean {\n",
        "  /*PASTE_CLEAN*/\n",
        "}\n",
        "namespace external {\n",
        "  enum class Local { L = 1 };\n",
        "  constexpr Local operator~(Local l) { return l; }\n",
        "  using ::legacy::detail::operator~;\n",
        "  using ::single::detail::operator~;\n",
        "}\n",
    );

    let scratch = Scratch::new();
    for compat in [19, 22] {
        // Part 1: Split overload set.
        let split_file = scratch.write(&format!("wp5230-split-c{compat}.cpp"), split_src);
        parse_at_compat(&split_file, split_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let first_detail = ns(ast, &["legacy", "detail"]);
            let mason = ast.symbols().intern("mason");
            // Move only the first `namespace legacy::detail` opening; second stays retained.
            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_detail],
                mason,
                &[],
            )
            .expect("split session");

            let macro_off = find(split_src, "ENABLE() using ::legacy::detail::operator~")
                + "ENABLE() using ::legacy::detail::".len();
            let [macro_row] = spelled_rows(fe, macro_off, RefRole::UsingDecl)[..] else {
                panic!("expected one macro UsingDecl row");
            };
            let plain_off =
                find(split_src, "namespace external { using ::legacy::detail::operator~;")
                    + "namespace external { using ::legacy::detail::".len();
            let plain_row = row(fe, plain_off, RefRole::UsingDecl);
            let plain_detail_nns = row(
                fe,
                find(split_src, "namespace external { using ::legacy::detail::operator~;")
                    + "namespace external { using ::legacy::".len(),
                RefRole::Nns,
            );

            for (label, id) in [("macro", macro_row), ("plain", plain_row)] {
                assert_eq!(
                    respell_admissible_projected(&split, id, 2, true),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} split {label} projected"
                );
                assert_eq!(
                    respell_admissible(&split, id, 2, NsRef::Real(first_detail), true),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} split {label} retained target"
                );
                assert_eq!(
                    respell_admissible(&split, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} split {label} unchanged"
                );
            }
            assert_eq!(
                respell_admissible_projected(&split, plain_detail_nns, 1, true),
                Err(RequalReason::QualifierUnstable),
                "c{compat} split detail Nns"
            );
        });

        // Part 2: Lost overload, gained overload, destination conflict, moved-using conflict,
        // and non-conflicting enclosing overload control.
        let cf_file = scratch.write(&format!("wp5230-cf-ovl-c{compat}.cpp"), cf_src);
        let edited_control = parse_at_compat(&cf_file, cf_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let op_tilde = DeclName::operator(OverloadedOperator::Tilde);
            let legacy_detail = ns(ast, &["legacy", "detail"]);
            let single_detail = ns(ast, &["single", "detail"]);
            let dest_extra = ns(ast, &["dest_extra"]);
            let dest_conflict = ns(ast, &["dest_conflict"]);
            let dest_clean = ns(ast, &["dest_clean"]);
            let external = ns(ast, &["external"]);

            let legacy_ops: Vec<DeclId> =
                ast.lookup_local(legacy_detail, op_tilde).iter_ordinary().collect();
            assert_eq!(legacy_ops.len(), 2, "expected two legacy::detail::operator~ overloads");
            let single_op = ast
                .lookup_local(single_detail, op_tilde)
                .single()
                .expect("one single::detail::operator~");

            let paste_loc = |marker: &str| {
                fe.sm.loc(fe.main_file.unwrap(), u32::try_from(find(cf_src, marker)).unwrap())
            };
            let legacy_using_row = row(
                fe,
                find(cf_src, "using ::legacy::detail::operator~;")
                    + "using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            let single_using_row = row(
                fe,
                find(cf_src, "using ::single::detail::operator~;")
                    + "using ::single::detail::".len(),
                RefRole::UsingDecl,
            );

            // (a) Lost overload: only 1 of 2 `legacy::detail::operator~` moves to `dest_clean`.
            let lost_cf = NsCounterfactual {
                remove: &[(NsRef::Real(legacy_detail), legacy_ops[0])],
                add: &[(NsRef::Real(dest_clean), legacy_ops[0])],
                ..NsCounterfactual::NONE
            };
            let lost_placements = [(legacy_ops[0], paste_loc("/*PASTE_CLEAN*/"))];
            let lost_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &lost_cf,
                &lost_placements,
            )
            .expect("lost-overload session");
            assert_eq!(
                respell_admissible(
                    &lost_session,
                    legacy_using_row,
                    2,
                    NsRef::Real(dest_clean),
                    true
                ),
                Err(RequalReason::QualifierUnstable),
                "c{compat} lost overload to dest_clean"
            );
            assert_eq!(
                respell_admissible(
                    &lost_session,
                    legacy_using_row,
                    2,
                    NsRef::Real(legacy_detail),
                    true
                ),
                Err(RequalReason::QualifierUnstable),
                "c{compat} lost overload keeping legacy::detail"
            );
            assert_eq!(
                respell_admissible_projected(&lost_session, legacy_using_row, 2, true),
                Err(RequalReason::QualifierUnstable),
                "c{compat} lost overload projected"
            );

            // (b) Gained overload: `single::detail::operator~` moves to `dest_extra`, which
            // already declares `operator~(Extra)` before the `using`.
            let gained_cf = NsCounterfactual {
                remove: &[(NsRef::Real(single_detail), single_op)],
                add: &[(NsRef::Real(dest_extra), single_op)],
                ..NsCounterfactual::NONE
            };
            let gained_placements = [(single_op, paste_loc("/*PASTE_EXTRA*/"))];
            let gained_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &gained_cf,
                &gained_placements,
            )
            .expect("gained-overload session");
            assert_eq!(
                respell_admissible(
                    &gained_session,
                    single_using_row,
                    2,
                    NsRef::Real(dest_extra),
                    true
                ),
                Err(RequalReason::QualifierUnstable),
                "c{compat} gained overload"
            );
            assert_eq!(
                respell_admissible_projected(&gained_session, single_using_row, 2, true),
                Err(RequalReason::QualifierUnstable),
                "c{compat} gained overload projected"
            );

            // (c) Conflicting overload in target namespace `dest_conflict`: moving `single_op`
            // into a namespace that already declares `operator~(S1)` refuses.
            let conflict_cf = NsCounterfactual {
                remove: &[(NsRef::Real(single_detail), single_op)],
                add: &[(NsRef::Real(dest_conflict), single_op)],
                ..NsCounterfactual::NONE
            };
            let conflict_placements = [(single_op, paste_loc("/*PASTE_CONFLICT*/"))];
            let conflict_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &conflict_cf,
                &conflict_placements,
            )
            .expect("conflict session");
            assert!(
                respell_admissible(
                    &conflict_session,
                    single_using_row,
                    2,
                    NsRef::Real(dest_conflict),
                    true
                )
                .is_err(),
                "c{compat} conflicting overload in destination must refuse"
            );

            // (d) Moving the `using`-declaration itself into `dest_conflict` (which already
            // declares conflicting `operator~(S1)`) refuses via `check_added_conflicts`.
            let using_decl =
                ast.written_refs.get(single_using_row).enclosing.expect("using decl enclosing");
            assert_eq!(ast.decls.get(using_decl).kind(), DeclKind::Using);
            let move_using_cf = NsCounterfactual {
                remove: &[(NsRef::Real(external), using_decl)],
                add: &[(NsRef::Real(dest_conflict), using_decl)],
                ..NsCounterfactual::NONE
            };
            let move_using_placements = [(using_decl, paste_loc("/*PASTE_CONFLICT*/"))];
            let move_using_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &move_using_cf,
                &move_using_placements,
            )
            .expect("move-using session");
            assert!(
                respell_admissible(
                    &move_using_session,
                    single_using_row,
                    2,
                    NsRef::Real(single_detail),
                    true
                )
                .is_err(),
                "c{compat} moving using-decl into conflicting namespace must refuse"
            );

            // (e) Control: `namespace external` already declares a non-conflicting
            // `operator~(Local)`, and moving `single_op` to `dest_clean` certifies cleanly.
            let clean_cf = NsCounterfactual {
                remove: &[(NsRef::Real(single_detail), single_op)],
                add: &[(NsRef::Real(dest_clean), single_op)],
                ..NsCounterfactual::NONE
            };
            let clean_placements = [(single_op, paste_loc("/*PASTE_CLEAN*/"))];
            let clean_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &clean_cf,
                &clean_placements,
            )
            .expect("clean move session");
            let path = respell_admissible_projected(&clean_session, single_using_row, 2, true)
                .expect("non-conflicting enclosing overload certifies");
            assert_eq!(spell(ast, &path, true), "::dest_clean::");

            cf_src
                .replace(
                    "  constexpr ::single::detail::S1 operator~(::single::detail::S1 e) { return e; }\n",
                    "",
                )
                .replace(
                    "  /*PASTE_CLEAN*/\n",
                    "  constexpr ::single::detail::S1 operator~(::single::detail::S1 e) { return e; }\n",
                )
                .replace(
                    "using ::single::detail::operator~;",
                    "using ::dest_clean::operator~;",
                )
        });

        let runtime = format!(
            "{edited_control}\nint main() {{\n  \
             auto a = external::operator~(external::Local::L);\n  \
             auto b = external::operator~(single::detail::S1::A);\n  \
             return (a == external::Local::L && b == single::detail::S1::A) ? 0 : 1;\n}}\n"
        );
        let edited_file = scratch.write(&format!("wp5230-cf-control-c{compat}.cpp"), &runtime);
        parse_at_compat(&edited_file, &runtime, compat, |_, _, _| {});
        clang_run(&edited_file, compat);
    }
}

/// Macro multi-landing certification and refusal, macro-constructed/pasted
/// operator terminals, trivia (`TriviaInExtent`), class-member operator and
/// conversion `using`-declarators, and non-operator `using`-declaration
/// parity (`[namespace.udecl]/1, /7-8`, `[class.conv.fct]/1`, `[lex.phases]`,
/// KM-3).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks multi-landing macros, pasted/trivia/class-member refusals, and ident control"
)]
fn macro_trivia_class_member_and_non_operator_controls() {
    let src = concat!(
        "namespace legacy::detail {\n",
        "  enum class E { One = 1 };\n",
        "  constexpr E operator~(E e) { return e; }\n",
        "  constexpr E &operator+=(E &a, E) { return a; }\n",
        "  constexpr int helper() { return 42; }\n",
        "  struct Base {\n",
        "    operator int() const { return 1; }\n",
        "    int operator()(int x) const { return x; }\n",
        "    int operator[](int x) const { return x; }\n",
        "    int operator+(int x) const { return x; }\n",
        "  };\n",
        "}\n",
        "struct Derived : ::legacy::detail::Base {\n",
        "  using ::legacy::detail::Base::operator int;\n",
        "  using ::legacy::detail::Base::operator();\n",
        "  using ::legacy::detail::Base::operator[];\n",
        "  using ::legacy::detail::Base::operator+;\n",
        "};\n",
        "#define ENABLE_R() using ::legacy::detail::operator~\n",
        "#define ENABLE_U() using legacy::detail::operator~\n",
        "#define ENABLE_FN() using ::legacy::detail::helper\n",
        "#define OP ~\n",
        "#define ENABLE_OP() using ::legacy::detail::operator OP\n",
        "#define PASTE(A, B) using ::legacy::detail::operator A##B\n",
        "#define ENABLE_ARG(X) using ::legacy::detail::operator X\n",
        "#define ENABLE_CMT() using ::legacy::detail::operator /*c*/ ~\n",
        "namespace landing_a { ENABLE_R(); ENABLE_U(); ENABLE_FN(); }\n",
        "namespace landing_b { namespace mason {} ENABLE_R(); ENABLE_U(); }\n",
        "namespace bad_plain_macro { using ::legacy::detail::operator OP; }\n",
        "namespace bad_body_macro { ENABLE_OP(); }\n",
        "namespace bad_paste { PASTE(+, =); }\n",
        "namespace bad_arg { ENABLE_ARG(~); }\n",
        "namespace bad_macro_cmt { ENABLE_CMT(); }\n",
        "namespace bad_plain_cmt { using ::legacy::detail::operator /*c*/ ~; }\n",
        "namespace bad_plain_splice { using ::legacy::detail::operator \\\n~; }\n",
        "namespace plain_ident { using ::legacy::detail::helper; }\n",
    );

    let scratch = Scratch::new();
    for compat in [19, 22] {
        let file = scratch.write(&format!("wp5230-controls-c{compat}.cpp"), src);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let detail = ns(ast, &["legacy", "detail"]);
            let target_path = rename_legacy_to_mason(ast);
            let cf =
                NsCounterfactual { rename_ns: &[(legacy, &target_path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            // 1. Multi-landing rooted macro: both landings certify.
            let r_off = find(src, "ENABLE_R() using ::legacy::detail::operator~")
                + "ENABLE_R() using ::legacy::detail::".len();
            let r_rows = spelled_rows(fe, r_off, RefRole::UsingDecl);
            assert_eq!(r_rows.len(), 2, "c{compat} expected 2 landings for ENABLE_R");
            let cert_r = placement_certificate(&session, r_rows[0], 2, NsRef::Real(detail), true)
                .expect("ENABLE_R placement certificate");
            assert_eq!(cert_r.landings.len(), 2, "c{compat} ENABLE_R landings");
            assert_eq!(cert_r.admissible(), Ok(()), "c{compat} ENABLE_R admissible");
            for &id in &r_rows {
                let path = respell_admissible_projected(&session, id, 2, true).unwrap();
                assert_eq!(spell(ast, &path, true), "::mason::detail::");
            }

            // 2. Multi-landing unrooted macro where landing 2 shadows `mason`: refuses whole!
            let u_off = find(src, "ENABLE_U() using legacy::detail::operator~")
                + "ENABLE_U() using legacy::detail::".len();
            let u_rows = spelled_rows(fe, u_off, RefRole::UsingDecl);
            assert_eq!(u_rows.len(), 2, "c{compat} expected 2 landings for ENABLE_U");
            let cert_u = placement_certificate(&session, u_rows[0], 2, NsRef::Real(detail), false)
                .expect("ENABLE_U placement certificate");
            assert_eq!(cert_u.landings.len(), 2, "c{compat} ENABLE_U landings");
            assert_eq!(cert_u.landings[0].verdict, Ok(()), "c{compat} ENABLE_U landing 0");
            assert_eq!(
                cert_u.landings[1].verdict,
                Err(RequalReason::QualifierUnstable),
                "c{compat} ENABLE_U landing 1 shadowed by namespace mason"
            );
            assert_eq!(
                respell_admissible(&session, u_rows[0], 2, NsRef::Real(detail), false),
                Err(RequalReason::QualifierUnstable),
                "c{compat} ENABLE_U unrooted refuses whole"
            );
            // Switching `ENABLE_U` to rooted `::mason::detail::` bypasses `landing_b::mason`!
            let u_rooted = respell_admissible(&session, u_rows[0], 2, NsRef::Real(detail), true)
                .expect("c{compat} ENABLE_U rooted bypasses local mason");
            assert_eq!(spell(ast, &u_rooted, true), "::mason::detail::");

            // 3. Macro-constructed / pasted / argument-split operator terminals refuse.
            let plain_op_macro = row(
                fe,
                find(src, "using ::legacy::detail::operator OP;")
                    + "using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            assert_eq!(
                respell_admissible(&session, plain_op_macro, 2, NsRef::Real(detail), true),
                Err(RequalReason::InsideMacroInvocation),
                "c{compat} plain operator OP"
            );

            let body_op_off = find(src, "ENABLE_OP() using ::legacy::detail::operator OP")
                + "ENABLE_OP() using ::legacy::detail::".len();
            let [body_op_macro] = spelled_rows(fe, body_op_off, RefRole::UsingDecl)[..] else {
                panic!("expected one ENABLE_OP row");
            };
            let mason_parent = session.projected_owner(detail).expect("projected parent of detail");
            for replaced in [1u8, 2u8] {
                let target = if replaced == 1 { mason_parent } else { NsRef::Real(detail) };
                assert_eq!(
                    respell_admissible(&session, body_op_macro, replaced, target, true),
                    Err(RequalReason::InsideMacroInvocation),
                    "c{compat} ENABLE_OP replaced={replaced}"
                );
            }

            let paste_off = find(src, "PASTE(A, B) using ::legacy::detail::operator A##B")
                + "PASTE(A, B) using ::legacy::detail::".len();
            let [paste_row] = spelled_rows(fe, paste_off, RefRole::UsingDecl)[..] else {
                panic!("expected one PASTE row");
            };
            let paste_err = respell_admissible(&session, paste_row, 2, NsRef::Real(detail), true)
                .expect_err("c{compat} PASTE must refuse");
            assert!(
                matches!(
                    paste_err,
                    RequalReason::InsideMacroInvocation
                        | RequalReason::Landing(LandingReason::Pasted)
                        | RequalReason::NoEvidence
                ),
                "c{compat} unexpected PASTE refusal: {paste_err:?}"
            );

            let arg_off = find(src, "ENABLE_ARG(X) using ::legacy::detail::operator X")
                + "ENABLE_ARG(X) using ::legacy::detail::".len();
            let [arg_row] = spelled_rows(fe, arg_off, RefRole::UsingDecl)[..] else {
                panic!("expected one ENABLE_ARG row");
            };
            let arg_err = respell_admissible(&session, arg_row, 2, NsRef::Real(detail), true)
                .expect_err("c{compat} ENABLE_ARG must refuse");
            assert!(
                matches!(arg_err, RequalReason::InsideMacroInvocation | RequalReason::NoEvidence),
                "c{compat} unexpected ENABLE_ARG refusal: {arg_err:?}"
            );

            // 4. Trivia (`TriviaInExtent`) in plain comment, plain line-splice, and macro comment.
            let plain_cmt = row(
                fe,
                find(src, "using ::legacy::detail::operator /*c*/ ~;")
                    + "using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            assert_eq!(
                respell_admissible(&session, plain_cmt, 2, NsRef::Real(detail), true),
                Err(RequalReason::TriviaInExtent),
                "c{compat} plain comment"
            );
            let plain_splice = row(
                fe,
                find(src, "using ::legacy::detail::operator \\\n~;")
                    + "using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            assert_eq!(
                respell_admissible(&session, plain_splice, 2, NsRef::Real(detail), true),
                Err(RequalReason::TriviaInExtent),
                "c{compat} plain line splice"
            );
            let macro_cmt_off = find(src, "ENABLE_CMT() using ::legacy::detail::operator /*c*/ ~")
                + "ENABLE_CMT() using ::legacy::detail::".len();
            let [macro_cmt] = spelled_rows(fe, macro_cmt_off, RefRole::UsingDecl)[..] else {
                panic!("expected one ENABLE_CMT row");
            };
            for replaced in [1u8, 2u8] {
                let target = if replaced == 1 { mason_parent } else { NsRef::Real(detail) };
                assert_eq!(
                    respell_admissible(&session, macro_cmt, replaced, target, true),
                    Err(RequalReason::TriviaInExtent),
                    "c{compat} ENABLE_CMT replaced={replaced}"
                );
            }

            // 5. Class-member operator & conversion-function `UsingDecl` stay refused.
            for needle in [
                "using ::legacy::detail::Base::operator int;",
                "using ::legacy::detail::Base::operator();",
                "using ::legacy::detail::Base::operator[];",
                "using ::legacy::detail::Base::operator+;",
            ] {
                let off = find(src, needle) + "using ::legacy::detail::Base::".len();
                let id = row(fe, off, RefRole::UsingDecl);
                assert_eq!(
                    respell_admissible(&session, id, 2, NsRef::Real(detail), true),
                    Err(RequalReason::UnsupportedForm),
                    "c{compat} class member {needle}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 2, true),
                    Err(RequalReason::NotNamespaceMember),
                    "c{compat} class member projected {needle}"
                );
            }

            // 6. Non-operator `using`-declaration sanity twin (unchanged behavior).
            let plain_fn = row(
                fe,
                find(src, "using ::legacy::detail::helper;") + "using ::legacy::detail::".len(),
                RefRole::UsingDecl,
            );
            let macro_fn_off = find(src, "ENABLE_FN() using ::legacy::detail::helper")
                + "ENABLE_FN() using ::legacy::detail::".len();
            let [macro_fn] = spelled_rows(fe, macro_fn_off, RefRole::UsingDecl)[..] else {
                panic!("expected one ENABLE_FN row");
            };
            for (label, id) in [("plain-fn", plain_fn), ("macro-fn", macro_fn)] {
                let path = respell_admissible_projected(&session, id, 2, true)
                    .unwrap_or_else(|e| panic!("c{compat} {label}: {e:?}"));
                assert_eq!(spell(ast, &path, true), "::mason::detail::", "c{compat} {label}");
            }
        });
    }
}
