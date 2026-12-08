//! WP-4781: TU-wide `using`-declaration and `using enum` soundness checks for
//! in-place qualifier split projections (`[namespace.udecl]`, `[over.match]`,
//! `[enum.udecl]`, `[basic.lookup.qual]`).

use std::process::Command;

use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_member_declarator_in_place,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
};

use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

fn run_clang_exit_code(sources: &Sources, compat: &str, name: &str, program: &str) -> Option<i32> {
    let path = sources.0.join(format!("{name}-{compat}.cpp"));
    let exe = path.with_extension("run");
    std::fs::write(&path, program).unwrap();
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {name}: {e}"),
    };
    let diag = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{compiler} {name} failed to compile:\n{diag}\n{program}");
    let status = Command::new(&exe).status().unwrap();
    Some(status.code().unwrap_or(-1))
}

fn opening_nth(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    fe.ast
        .namespace_defs()
        .filter(|n| {
            fe.ast
                .decls
                .get(n.decl)
                .name()
                .as_ident()
                .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing opening {name}[{nth}]"))
        .decl
}

fn redecl_row(fe: &FrontEnd<'_, '_>, source: &str, declarator: &str) -> WrittenRefId {
    let tail_offset = declarator.rfind("::").unwrap() + 2;
    let mut start = 0;
    while let Some(pos) = source[start..].find(declarator) {
        let offset = start + pos + tail_offset;
        let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
        if let Some((id, _)) =
            fe.ast.written_refs.iter().find(|(_, r)| r.role == RefRole::Redecl && r.range.lo == loc)
        {
            return id;
        }
        start += pos + declarator.len();
    }
    panic!("missing declarator row for {declarator}")
}

fn unqualified_redecl_row(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> WrittenRefId {
    let offset = source.rfind(needle).unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing unqualified declarator row for {needle}"))
}

fn assert_refuses_in_place(label: &str, source: &str, decl_anchor: &str, sel_nth: usize) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", sel_nth);
            let acme = ast.symbols().intern("acme");
            let terminal = redecl_row(fe, source, decl_anchor);
            assert_eq!(
                respell_out_of_line_in_place(&session, terminal, &[chosen], acme),
                Err(RequalReason::QualifierUnstable),
                "{label} c{compat} out_of_line"
            );
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &session,
                        terminal,
                        &[chosen],
                        acme,
                        form
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} {form:?}"
                );
            }
        });
    }
}

fn assert_certifies_in_place(label: &str, source: &str, decl_anchor: &str, sel_nth: usize) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", sel_nth);
            let acme = ast.symbols().intern("acme");
            let parts: Vec<&str> = decl_anchor.split("::").collect();
            let mut expected = vec![acme];
            for &seg in &parts[1..parts.len() - 1] {
                expected.push(ast.symbols().intern(seg));
            }
            let terminal = redecl_row(fe, source, decl_anchor);
            assert_eq!(
                respell_out_of_line_in_place(&session, terminal, &[chosen], acme),
                Ok(expected),
                "{label} c{compat} out_of_line"
            );
            for form in FORMS {
                assert!(
                    respell_namespace_declarator_in_place(
                        &session,
                        terminal,
                        &[chosen],
                        acme,
                        form
                    )
                    .is_ok(),
                    "{label} c{compat} {form:?}"
                );
            }
        });
    }
}

fn assert_all_apis_refuse_split(
    sources: &Sources,
    compat: &str,
    label: &str,
    source: &str,
    check_member_and_c: bool,
) {
    sources.check(compat, |fe| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let chosen = opening_nth(fe, "detail", 1);
        let acme = ast.symbols().intern("acme");
        let anchor_row = redecl_row(fe, source, "legacy::detail::anchor");
        assert_eq!(
            respell_out_of_line_in_place(&session, anchor_row, &[chosen], acme),
            Err(RequalReason::QualifierUnstable),
            "{label} c{compat} out_of_line"
        );
        for form in FORMS {
            assert_eq!(
                respell_namespace_declarator_in_place(&session, anchor_row, &[chosen], acme, form),
                Err(RequalReason::QualifierUnstable),
                "{label} c{compat} ns {form:?}"
            );
        }
        if check_member_and_c {
            let box_get = redecl_row(fe, source, "legacy::detail::Box::get");
            for form in FORMS {
                assert_eq!(
                    respell_member_declarator_in_place(&session, box_get, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} member {form:?}"
                );
            }
            let c_row = unqualified_redecl_row(fe, source, "c_anchor() {");
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_in_place(&session, c_row, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} c-linkage {form:?}"
                );
            }
        }
    });
}

/// WP-4781 (`[namespace.udecl]`, `[over.match]`): TU-scope and block-scope
/// `using`-declarations naming an overload set split across moved and retained
/// openings silently change overload resolution under an in-place rename; clang
/// 19/22 confirm original exits 0 and naive edit exits 1, and every in-place
/// API (out-of-line, namespace declarator forms, member declarator, C-linkage)
/// refuses with `QualifierUnstable`.
#[test]
fn wp4781_split_using_overload_set_clang_oracle_and_all_in_place_apis() {
    let tu_src = "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail {
  int f(long);
  int anchor();
  struct Box { int get(); };
  extern \"C\" int c_anchor();
}
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
int legacy::detail::Box::get() { return 0; }
extern \"C\" int c_anchor() { return 0; }
using legacy::detail::f;
int main() { return f(42L); }
";
    let tu_edited = tu_src
        .replacen(
            "namespace legacy::detail {\n  int f(long);",
            "namespace acme::detail {\n  int f(long);",
            1,
        )
        .replacen("int legacy::detail::f(long)", "int ::acme::detail::f(long)", 1)
        .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1)
        .replacen("int legacy::detail::Box::get()", "int ::acme::detail::Box::get()", 1);

    let block_src = "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
int caller() {
  using legacy::detail::f;
  return f(42L);
}
int main() { return caller(); }
";
    let block_edited = block_src
        .replacen(
            "namespace legacy::detail { int f(long);",
            "namespace acme::detail { int f(long);",
            1,
        )
        .replacen("int legacy::detail::f(long)", "int ::acme::detail::f(long)", 1)
        .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1);

    for (label, source, edited, check_member_and_c) in [
        ("tu-split-overload", tu_src, tu_edited.as_str(), true),
        ("block-split-overload", block_src, block_edited.as_str(), false),
    ] {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source)
            {
                assert_eq!(rc, 0, "{label} c{compat}: original must exit 0");
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-edit"), edited)
            {
                assert_eq!(rc, 1, "{label} c{compat}: naive edit silently changes return to 1");
            }
            assert_all_apis_refuse_split(&sources, compat, label, source, check_member_and_c);
        }
    }
}

const TU_NS_BLOCK_REFUSAL_CASES: &[(&str, &str, &str, usize)] = &[
    (
        "tu-all-moved",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { int moved_f(); }
int legacy::detail::moved_f() { return 1; }
using legacy::detail::moved_f;
",
        "legacy::detail::moved_f",
        1,
    ),
    (
        "other-ns-split",
        "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
namespace other { using legacy::detail::f; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "retained-opening-split-second-shadow",
        "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
namespace legacy::detail { namespace inner { using legacy::detail::f; } }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "moved-opening-explicit-old-root",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  int anchor();
  namespace sub { using legacy::detail::anchor; }
}
int legacy::detail::anchor() { return 0; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "block-all-moved",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { int moved_f(); }
int legacy::detail::moved_f() { return 1; }
int h() { using legacy::detail::moved_f; return moved_f(); }
",
        "legacy::detail::moved_f",
        1,
    ),
    (
        "shadow-of-external-in-moved-opening",
        "\
namespace ext_ns { int ext(int) { return 1; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using ext_ns::ext; int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::ext;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "uninstantiated-template-block-using",
        "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long) { return 0; } int anchor(); }
int legacy::detail::anchor() { return 0; }
template<class T> int tmpl(T) { using legacy::detail::f; return 0; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "comma-separated-using-declarator-list",
        "\
namespace legacy::detail { int only_kept(int) { return 1; } }
namespace legacy::detail { int moved_f(long) { return 0; } int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::only_kept, legacy::detail::moved_f;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "inline-namespace-split-using",
        "\
namespace legacy::detail { inline namespace v1 { int f(int) { return 1; } } }
namespace legacy::detail { inline namespace v1 { int f(long) { return 0; } } int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::f;
",
        "legacy::detail::anchor",
        1,
    ),
];

/// WP-4781 (`[namespace.udecl]`, `[basic.lookup.qual]`): TU-, namespace-,
/// retained-scope, moved-scope-qualified, and block-scope `using`-declarations
/// referencing moved or split targets refuse with `QualifierUnstable`.
#[test]
fn wp4781_refuses_tu_namespace_and_block_using_declarations() {
    for &(label, source, anchor, sel_nth) in TU_NS_BLOCK_REFUSAL_CASES {
        assert_refuses_in_place(label, source, anchor, sel_nth);
    }
}

const CLASS_SCOPE_REFUSAL_CASES: &[(&str, &str, &str, usize)] = &[
    (
        "class-base-member",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { struct B { int f() { return 1; } }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B { using B::f; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-inheriting-ctor-unqualified-base",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { struct B { B(int) {} }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B { using B::B; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-inheriting-ctor-qualified-base",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { struct B { B(int) {} }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B { using legacy::detail::B::B; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-inheriting-implicit-only-ctors",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { struct B { int x = 1; }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B { using B::B; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-template-spec-base-member",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { T f() { return T{}; } };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B<int> { using B<int>::f; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-template-spec-inheriting-ctor",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { B(T) {} };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B<int> { using B<int>::B; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-template-spec-implicit-only-ctor",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { T x{}; };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
struct D : legacy::detail::B<int> { using B<int>::B; };
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-enum-member",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1, B = 2 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct D { using legacy::detail::E::A; };
",
        "legacy::detail::anchor",
        1,
    ),
];

/// WP-4781 (`[namespace.udecl]`, `[class.inhctor.init]`): class-scope
/// `using`-declarations naming base members, inheriting constructors (explicit,
/// implicit-only, and class template specializations), or enumerators under a
/// moved opening refuse with `QualifierUnstable`.
#[test]
fn wp4781_refuses_class_scope_using_declarations() {
    for &(label, source, anchor, sel_nth) in CLASS_SCOPE_REFUSAL_CASES {
        assert_refuses_in_place(label, source, anchor, sel_nth);
    }
}

/// WP-4781 (`[enum.udecl]`): `using enum` at TU, namespace, block, and class
/// scope — directly, through a namespace alias, or through a typedef alias —
/// refuses with `QualifierUnstable` when the target enum or alias moved.
#[test]
fn wp4781_refuses_using_enum_all_scopes_and_aliases() {
    let cases = [
        (
            "using-enum-tu",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
using enum legacy::detail::E;
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-ns",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
namespace other { using enum legacy::detail::E; }
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-block",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
int h() { using enum legacy::detail::E; return int(A); }
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-class",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
struct C { using enum legacy::detail::E; static constexpr legacy::detail::E v = A; };
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-ns-alias",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
namespace ld = legacy::detail;
using enum ld::E;
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-typedef-to-moved",
            "\
namespace legacy::detail { int keep(); }
namespace legacy::detail { enum class E { A = 1 }; int anchor(); }
int legacy::detail::anchor() { return 0; }
using EAlias = legacy::detail::E;
using enum EAlias;
",
            "legacy::detail::anchor",
            1,
        ),
        (
            "using-enum-moved-typedef-to-external",
            "\
namespace ext_ns { enum class ExtE { X = 1 }; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using EAlias = ext_ns::ExtE; int anchor(); }
int legacy::detail::anchor() { return 0; }
using enum legacy::detail::EAlias;
",
            "legacy::detail::anchor",
            1,
        ),
    ];
    for (label, source, anchor, sel_nth) in cases {
        assert_refuses_in_place(label, source, anchor, sel_nth);
    }
}

const ALIAS_MACRO_UNRESOLVED_CASES: &[(&str, &str, &str, usize)] = &[
    (
        "ns-alias-split-target",
        "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
namespace ld = legacy::detail;
using ld::f;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "ns-alias-moved-alias",
        "\
namespace ext_ns { int f(int) { return 1; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { namespace ld = ext_ns; int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::ld::f;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "macro-spelled-using",
        "\
#define BRING_IN(target) using target
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
BRING_IN(legacy::detail::f);
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "chained-using-split",
        "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
namespace a { using legacy::detail::f; }
namespace b { using a::f; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "unresolved-using-value",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { void f(); };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
template<class T> struct D : legacy::detail::B<T> {
  using legacy::detail::B<T>::f;
};
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "unresolved-using-typename",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { using type = T; };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
template<class T> struct D : legacy::detail::B<T> {
  using typename legacy::detail::B<T>::type;
};
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "unresolved-using-if-exists",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { void f(); };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
template<class T> struct D : legacy::detail::B<T> {
  using legacy::detail::B<T>::f __attribute__((using_if_exists));
};
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "using-pack",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { void f(T); };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
template<class... Ts> struct D : legacy::detail::B<Ts>... {
  using legacy::detail::B<Ts>::f...;
};
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "unresolved-using-via-alias-template",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  template<class T> struct B { void f(); };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
template<class T> using AliasB = legacy::detail::B<T>;
template<class T> struct D : AliasB<T> {
  using AliasB<T>::f;
};
",
        "legacy::detail::anchor",
        1,
    ),
];

/// WP-4781 (`[namespace.udecl]`, `[basic.lookup.qual]`): namespace-alias
/// `using` (moved/split target OR moved alias), macro-spelled `using`, chained
/// `using`, and unresolved/dependent `using` (`UnresolvedUsingValue`,
/// `UnresolvedUsingTypename`, `UnresolvedUsingIfExists`, `UsingPack`) refuse
/// with `QualifierUnstable`.
#[test]
fn wp4781_refuses_alias_macro_chained_and_unresolved_using() {
    for &(label, source, anchor, sel_nth) in ALIAS_MACRO_UNRESOLVED_CASES {
        assert_refuses_in_place(label, source, anchor, sel_nth);
    }
}

const POSITIVE_CONTROL_CASES: &[(&str, &str, &str, usize)] = &[
    (
        "only-retained-target",
        "\
namespace legacy::detail { int only_retained(int) { return 1; } }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::only_retained;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "using-before-later-moved-overload",
        "\
namespace legacy::detail { int f(int) { return 1; } }
using legacy::detail::f;
namespace legacy::detail { int f(long) { return 0; } int anchor(); }
int legacy::detail::anchor() { return 0; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "unrelated-namespace-using",
        "\
namespace other_ns { int f(int) { return 1; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return 0; }
using other_ns::f;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "class-and-base-move-together",
        "\
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  struct B { void f() {} };
  struct D : B { using B::f; };
  int anchor();
}
int legacy::detail::anchor() { return 0; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "using-enum-only-retained",
        "\
namespace legacy::detail { enum class KeptEnum { A = 1 }; }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return 0; }
using enum legacy::detail::KeptEnum;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "ns-alias-only-retained",
        "\
namespace legacy::detail { int only_retained(int) { return 1; } }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return 0; }
namespace ld = legacy::detail;
using ld::only_retained;
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "external-using-inside-moved-opening",
        "\
namespace other_ns { int helper() { return 1; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
",
        "legacy::detail::anchor",
        1,
    ),
    (
        "external-using-inside-moved-nested-opening",
        "\
namespace other_ns { int helper() { return 1; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { namespace sub { using other_ns::helper; using namespace other_ns; int anchor(); } }
namespace legacy::detail { int keep_after() { return 2; } }
int legacy::detail::sub::anchor() { return 0; }
",
        "legacy::detail::sub::anchor",
        1,
    ),
    (
        "non-split-rename-unchanged",
        "\
namespace legacy::detail { int f(int); }
int legacy::detail::f(int x) { return x; }
using legacy::detail::f;
",
        "legacy::detail::f",
        0,
    ),
];

/// WP-4781 positive controls (`[namespace.udecl]/11`, `[enum.udecl]`):
/// `using`-declarations whose targets stay entirely in retained openings,
/// appear before a later moved overload, name unrelated namespaces, move intact
/// with their enclosing class/opening, or appear in a non-split rename must
/// continue to certify.
#[test]
fn wp4781_positive_controls_still_certify() {
    for &(label, source, anchor, sel_nth) in POSITIVE_CONTROL_CASES {
        assert_certifies_in_place(label, source, anchor, sel_nth);
    }

    // Confirm with clang 19/22 that `using legacy::detail::f;` placed before a
    // later moved overload preserves runtime behavior after the certified edit
    // (`[namespace.udecl]/11`: the later overload was never in the using set).
    let before_src = "\
namespace legacy::detail { int f(int) { return 0; } }
using legacy::detail::f;
namespace legacy::detail { int f(long) { return 1; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return f(42L) + legacy::detail::anchor(); }
";
    let before_edited = before_src
        .replacen(
            "namespace legacy::detail { int f(long)",
            "namespace acme::detail { int f(long)",
            1,
        )
        .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1)
        .replacen("legacy::detail::anchor()", "acme::detail::anchor()", 1);
    let sources = Sources::new("", before_src);
    for compat in ["19", "22"] {
        if let Some(rc) = run_clang_exit_code(&sources, compat, "before-orig", before_src) {
            assert_eq!(rc, 0, "before-orig c{compat}: original must exit 0");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, "before-edit", &before_edited) {
            assert_eq!(rc, 0, "before-edit c{compat}: certified edit must still exit 0");
        }
    }
}

/// WP-4781 cross-check: a split session (`with_retained_openings`) also refuses
/// `respell_admissible` on a TU-scope `using`-declaration naming a split
/// overload set (`QualifierUnstable`).
#[test]
fn wp4781_split_session_also_refuses_split_tu_using() {
    let source = "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long) { return 0; } }
using legacy::detail::f;
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let moved_detail = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_detail],
                acme,
                &[],
            )
            .unwrap();
            let offset = source.rfind("legacy::detail::f").unwrap() + "legacy::detail::".len();
            let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
            let using_row = ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::UsingDecl && r.range.lo == loc).then_some(id)
                })
                .unwrap();
            assert_eq!(
                session.projected_ref_owner(using_row),
                Err(RequalReason::QualifierUnstable),
                "split session c{compat} must refuse split TU-scope using"
            );
        });
    }
}

/// WP-4781: namespace-scope `using`-decl, `using enum`, and
/// `using namespace` inside a MOVED opening of a split namespace are visible to
/// later retained openings, later retained out-of-line definitions, TU-scope
/// `using namespace` directives, and old-path qualified uses. Moving the
/// opening out of `legacy::detail` into `acme::detail` silently changes lookup
/// in every shape below (clang 19 & 22 exit `0 -> 1`).
const MOVED_USING_LEAK_ORACLE_CASES: &[(&str, &str, &str, usize, &str)] = &[
    (
        "shape-a-global-helper-shadowed-by-moved-using",
        "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
namespace legacy::detail { int g() { return helper(42L); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::helper;",
    ),
    (
        "shape-b-retained-overload-shadowed-by-moved-using",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { using other_ns::f; int anchor(); }
namespace legacy::detail { int g() { return f(42L); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::f;",
    ),
    (
        "shape-c-qualified-old-path-finds-moved-using",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { using other_ns::f; int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::f(42L); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::f;",
    ),
    (
        "shape-d-using-enum-in-moved-opening",
        "\
namespace other_ns { enum class E { A = 0 }; }
constexpr int A = 1;
namespace legacy::detail { int keep(); }
namespace legacy::detail { using enum other_ns::E; int anchor(); }
namespace legacy::detail { int g() { return static_cast<int>(A); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using enum other_ns::E;",
    ),
    (
        "shape-e-type-using-in-moved-opening",
        "\
namespace other_ns { struct T { char c[4]; }; }
struct T { char c[1]; };
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::T; int anchor(); }
namespace legacy::detail { int g() { return sizeof(T) == 4 ? 0 : 1; } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::T;",
    ),
    (
        "shape-k-using-directive-in-moved-opening-retained-fallback",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace fallback { int f(int) { return 1; } }
namespace legacy::detail { using namespace fallback; }
namespace legacy::detail { using namespace other_ns; int anchor(); }
namespace legacy::detail { int g() { return f(42L); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using namespace other_ns;",
    ),
    (
        "shape-k2-using-directive-in-moved-opening-global",
        "\
namespace other_ns { int f(long) { return 0; } }
int f(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using namespace other_ns; int anchor(); }
namespace legacy::detail { int g() { return f(42L); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using namespace other_ns;",
    ),
    (
        "shape-k3-using-directive-in-moved-opening-qualified",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace fallback { int f(int) { return 1; } }
namespace legacy::detail { using namespace fallback; }
namespace legacy::detail { using namespace other_ns; int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::f(42L); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using namespace other_ns;",
    ),
    (
        "shape-inline-ns-moved-using",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { inline namespace v1 { using other_ns::f; int anchor(); } }
namespace legacy::detail { int g() { return f(42L); } }
int legacy::detail::v1::anchor() { return 0; }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::v1::anchor",
        1,
        "namespace legacy::detail { inline namespace v1 {",
    ),
    (
        "shape-ool-retained-def-after-moved-using",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace legacy::detail { int f(int) { return 1; } int g(); }
namespace legacy::detail { using other_ns::f; int anchor(); }
int legacy::detail::anchor() { return 0; }
int legacy::detail::g() { return f(42L); }
int main() { return legacy::detail::g(); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::f;",
    ),
    (
        "shape-tu-using-dir-sees-moved-using",
        "\
namespace other_ns { int f(long) { return 0; } }
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { using other_ns::f; int anchor(); }
int legacy::detail::anchor() { return 0; }
using namespace legacy::detail;
int main() { return f(42L); }
",
        "legacy::detail::anchor",
        1,
        "namespace legacy::detail { using other_ns::f;",
    ),
];

#[test]
fn wp4781_moved_opening_using_leaks_refuse_and_match_clang_oracle() {
    for &(label, source, anchor, sel_nth, moved_open_prefix) in MOVED_USING_LEAK_ORACLE_CASES {
        let edited = source
            .replacen(
                moved_open_prefix,
                &moved_open_prefix.replacen(
                    "namespace legacy::detail",
                    "namespace acme::detail",
                    1,
                ),
                1,
            )
            .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1)
            .replacen("int legacy::detail::v1::anchor()", "int ::acme::detail::v1::anchor()", 1);
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source)
            {
                assert_eq!(rc, 0, "{label} c{compat}: original program must exit 0");
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-edit"), &edited)
            {
                assert_eq!(
                    rc, 1,
                    "{label} c{compat}: naive in-place edit must silently change exit code 0 -> 1"
                );
            }
        }
        assert_refuses_in_place(label, source, anchor, sel_nth);
    }
}
