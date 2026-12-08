//! WP-4780: in-place qualifier split checks for uses inside selected openings
//! and out-of-line bodies of moved declarations that resolved to retained
//! declarations (`[basic.lookup.unqual]`, `[namespace.memdef]`,
//! `[basic.lookup.argdep]`, `[over.match.oper]`, `[temp.dep.candidate]`,
//! `[dcl.link]`).

use std::process::Command;

use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_member_declarator_in_place,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
};

use super::member::clang;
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
    let offset = source.find(declarator).unwrap() + declarator.rfind("::").unwrap() + 2;
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing declarator row for {declarator}"))
}

fn assert_selected_refuses(
    sources: &Sources,
    compat: &str,
    label: &str,
    source: &str,
    sel_nth: usize,
    anchor: &str,
    expected: RequalReason,
) {
    sources.check(compat, |fe| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let chosen = opening_nth(fe, "detail", sel_nth);
        let acme = ast.symbols().intern("acme");
        let terminal = redecl_row(fe, source, anchor);
        assert_eq!(
            respell_out_of_line_in_place(&session, terminal, &[chosen], acme),
            Err(expected),
            "{label} c{compat} out_of_line"
        );
        for form in FORMS {
            assert_eq!(
                respell_namespace_declarator_in_place(&session, terminal, &[chosen], acme, form),
                Err(expected),
                "{label} c{compat} {form:?}"
            );
        }
    });
}

fn assert_silent_change_and_refuse(
    label: &str,
    source: &str,
    edited: &str,
    sel_nth: usize,
    expected: RequalReason,
) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        if let Some(rc) = run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source) {
            assert_eq!(rc, 0, "{label} c{compat}: original must exit 0");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, &format!("{label}-edit"), edited) {
            assert_ne!(rc, 0, "{label} c{compat}: naive rename must silently change runtime");
        }
        assert_selected_refuses(
            &sources,
            compat,
            label,
            source,
            sel_nth,
            "legacy::detail::anchor",
            expected,
        );
    }
}

/// WP-4780 (`[basic.lookup.unqual]`, `[namespace.memdef]`): inline bodies inside
/// a selected opening (plain, inside `extern "C++"` / `extern "C"` blocks, and
/// inside lambdas) that call a retained declaration under `old_root` must
/// refuse with `QualifierUnstable`; clang 19/22 confirm the unguarded rename
/// silently falls back to the outer overload (`orig=0`, `edited=1`).
#[test]
fn wp4780_in_place_refuses_inline_selected_body_calling_retained_helper() {
    let cases = [
        (
            "sel-inline-call",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { int use() { return helper(42); } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use() != 42; }
",
            "namespace legacy::detail { int use()",
            "namespace acme::detail { int use()",
            "legacy::detail::use()",
            "acme::detail::use()",
        ),
        (
            "sel-inline-extern-cxx",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
extern \"C++\" { namespace legacy::detail { int use() { return helper(42); } int anchor(); } }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use() != 42; }
",
            "namespace legacy::detail { int use()",
            "namespace acme::detail { int use()",
            "legacy::detail::use()",
            "acme::detail::use()",
        ),
        (
            "sel-inline-extern-c-struct",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { extern \"C\" { struct Box { int m() { return helper(42); } }; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box{}.m() != 42; }
",
            "namespace legacy::detail { extern \"C\"",
            "namespace acme::detail { extern \"C\"",
            "legacy::detail::Box{}",
            "acme::detail::Box{}",
        ),
        (
            "sel-inline-lambda",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { int use() { auto f = [] { return helper(42); }; return f(); } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use() != 42; }
",
            "namespace legacy::detail { int use()",
            "namespace acme::detail { int use()",
            "legacy::detail::use()",
            "acme::detail::use()",
        ),
    ];
    for (label, source, old_open, new_open, old_main, new_main) in cases {
        let edited = source
            .replacen(old_open, new_open, 1)
            .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
            .replacen(old_main, new_main, 1);
        assert_silent_change_and_refuse(label, source, &edited, 1, RequalReason::QualifierUnstable);
    }
}

type OolMovedCase = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

const OOL_MOVED_CASES: &[OolMovedCase] = &[
    (
        "sel-ool-fn",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { int use(); int anchor(); }
int legacy::detail::use() { return helper(42); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use() != 42; }
",
        &[
            ("namespace legacy::detail { int use", "namespace acme::detail { int use"),
            ("int legacy::detail::use", "int ::acme::detail::use"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::use()", "acme::detail::use()"),
        ],
    ),
    (
        "sel-ool-member",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { struct S { int m(); }; int anchor(); }
int legacy::detail::S::m() { return helper(42); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::S{}.m() != 42; }
",
        &[
            ("namespace legacy::detail { struct S", "namespace acme::detail { struct S"),
            ("int legacy::detail::S::m", "int ::acme::detail::S::m"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::S{}", "acme::detail::S{}"),
        ],
    ),
    (
        "sel-ool-static-data",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { struct S { static int v; }; int anchor(); }
int legacy::detail::S::v = helper(42);
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::S::v != 42; }
",
        &[
            ("namespace legacy::detail { struct S", "namespace acme::detail { struct S"),
            ("int legacy::detail::S::v", "int ::acme::detail::S::v"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::S::v", "acme::detail::S::v"),
        ],
    ),
    (
        "sel-ool-class-template-member",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { template<class T> struct Box { int m(); }; int anchor(); }
template<class T> int legacy::detail::Box<T>::m() { return helper(42); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box<int>{}.m() != 42; }
",
        &[
            (
                "namespace legacy::detail { template<class T>",
                "namespace acme::detail { template<class T>",
            ),
            ("int legacy::detail::Box<T>::m", "int ::acme::detail::Box<T>::m"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::Box<int>{}", "acme::detail::Box<int>{}"),
        ],
    ),
    (
        "sel-ool-nested-class",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { struct Outer { struct Inner; }; int anchor(); }
struct legacy::detail::Outer::Inner { int m() { return helper(42); } };
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Outer::Inner{}.m() != 42; }
",
        &[
            ("namespace legacy::detail { struct Outer", "namespace acme::detail { struct Outer"),
            ("struct legacy::detail::Outer::Inner", "struct ::acme::detail::Outer::Inner"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::Outer::Inner{}", "acme::detail::Outer::Inner{}"),
        ],
    ),
    (
        "sel-ool-lambda",
        "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { int use(); int anchor(); }
int legacy::detail::use() { auto f = [] { return helper(42); }; return f(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use() != 42; }
",
        &[
            ("namespace legacy::detail { int use", "namespace acme::detail { int use"),
            ("int legacy::detail::use", "int ::acme::detail::use"),
            ("int legacy::detail::anchor", "int ::acme::detail::anchor"),
            ("legacy::detail::use()", "acme::detail::use()"),
        ],
    ),
];

/// WP-4780 (`[namespace.memdef]/2`, `[basic.lookup.unqual]`): out-of-line bodies
/// of moved entities (free functions, member functions, static data members,
/// class template members, nested class methods, and lambdas inside out-of-line
/// bodies) run unqualified lookup in the renamed namespace after the split and
/// must refuse when they reference retained declarations; clang 19/22 confirm
/// silent runtime changes (`orig=0`, `edited=1`).
#[test]
fn wp4780_in_place_refuses_out_of_line_moved_bodies_calling_retained_helper() {
    for &(label, source, reps) in OOL_MOVED_CASES {
        let mut edited = source.to_owned();
        for &(from, to) in reps {
            edited = edited.replacen(from, to, 1);
        }
        assert_silent_change_and_refuse(label, source, &edited, 1, RequalReason::QualifierUnstable);
    }

    // Also verify `respell_member_declarator_in_place` refuses on `S::m`.
    let member_src = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { struct S { int m(); }; }
int legacy::detail::S::m() { return helper(42); }
";
    let sources = Sources::new("", member_src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let terminal = row(fe, member_src, "S::m");
            for form in FORMS {
                assert_eq!(
                    respell_member_declarator_in_place(&session, terminal, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "sel-member-api c{compat} {form:?}"
                );
            }
        });
    }
}

const SELECTED_UNQUAL_ENTITY_CASES: &[(&str, &str, &str)] = &[
    (
        "sel-type",
        "namespace legacy::detail { struct Kept { int v = 42; }; }\n\
         namespace legacy::detail { int use() { Kept k; return k.v; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "unknown type name 'Kept'",
    ),
    (
        "sel-typedef",
        "namespace legacy::detail { using KeptAlias = int; }\n\
         namespace legacy::detail { KeptAlias use() { return 42; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "unknown type name 'KeptAlias'",
    ),
    (
        "sel-enum",
        "namespace legacy::detail { enum { KeptVal = 42 }; }\n\
         namespace legacy::detail { int use() { return KeptVal; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "undeclared identifier 'KeptVal'",
    ),
    (
        "sel-var",
        "namespace legacy::detail { constexpr int kept_var = 42; }\n\
         namespace legacy::detail { int use() { return kept_var; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "undeclared identifier 'kept_var'",
    ),
    (
        "sel-template-id",
        "namespace legacy::detail { template<class T> struct KeptBox { T v; }; }\n\
         namespace legacy::detail { int use() { KeptBox<int> b{42}; return b.v; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "KeptBox",
    ),
    (
        "sel-class-nns",
        "namespace legacy::detail { struct KeptHost { static constexpr int v = 42; }; }\n\
         namespace legacy::detail { int use() { return KeptHost::v; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "KeptHost",
    ),
    (
        "sel-relative-detail-qual",
        "namespace legacy::detail { int kept() { return 42; } }\n\
         namespace legacy::detail { int use() { return detail::kept(); } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "no member named 'kept'",
    ),
    (
        "sel-using-decl",
        "namespace legacy::detail { int kept() { return 42; } }\n\
         namespace legacy::detail { namespace inner { using detail::kept; } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "no member named 'kept'",
    ),
    (
        "sel-using-dir-kept-sub",
        "namespace legacy::detail { namespace kept_sub { int k() { return 42; } } }\n\
         namespace legacy::detail { using namespace kept_sub; int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "kept_sub",
    ),
    (
        "sel-via-retained-using-decl",
        "namespace other { int ext_fn() { return 42; } }\n\
         namespace legacy::detail { using other::ext_fn; }\n\
         namespace legacy::detail { int use() { return ext_fn(); } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "undeclared identifier 'ext_fn'",
    ),
    (
        "sel-via-retained-using-dir",
        "namespace other { int ext_fn() { return 42; } }\n\
         namespace legacy::detail { using namespace other; }\n\
         namespace legacy::detail { int use() { return ext_fn(); } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "undeclared identifier 'ext_fn'",
    ),
    (
        "sel-via-retained-ns-alias",
        "namespace other { int ext_fn() { return 42; } }\n\
         namespace legacy::detail { namespace al = other; }\n\
         namespace legacy::detail { int use() { return al::ext_fn(); } int anchor(); }\n\
         int legacy::detail::anchor() { return 0; }\n",
        "al",
    ),
];

/// WP-4780 (`[basic.lookup.unqual]`, `[basic.lookup.qual]`): unqualified types,
/// typedefs, class names, enumerators, variables, template-ids, relative
/// qualifiers (`detail::helper`, `sub::kept`), `using`-declarations,
/// `using namespace` directives, and retained aliases/directives referenced
/// from a selected opening must all refuse with `QualifierUnstable`.
#[test]
fn wp4780_in_place_refuses_selected_unqualified_types_vars_templates_enums_and_usings() {
    for &(label, source, clang_err) in SELECTED_UNQUAL_ENTITY_CASES {
        let sources = Sources::new("", source);
        let first_end = source.find('\n').unwrap() + 1;
        let second_start =
            source[first_end..].find("namespace legacy::detail {").unwrap() + first_end;
        let mut edited = String::new();
        edited.push_str(&source[..second_start]);
        edited.push_str(
            &source[second_start..]
                .replacen("namespace legacy::detail {", "namespace acme::detail {", 1)
                .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1),
        );
        for compat in ["19", "22"] {
            clang(
                &sources,
                compat,
                &format!("{edited}\nint main() {{ return 0; }}\n"),
                Some(clang_err),
            );
            assert_selected_refuses(
                &sources,
                compat,
                label,
                source,
                1,
                "legacy::detail::anchor",
                RequalReason::QualifierUnstable,
            );
        }
    }
}

/// WP-4780 (`[over.match.oper]/3`, `[basic.lookup.unqual]`,
/// `[basic.lookup.argdep]`): overloaded operators (including C++20 rewritten
/// `!=` and `<`) and ADL calls inside a selected opening that resolved to
/// retained operators or callees must refuse with `HiddenEntity`; clang 19/22
/// confirm silent runtime changes (`orig=0`, `edited=1`).
#[test]
fn wp4780_in_place_refuses_selected_operators_adl_and_rewritten_comparisons() {
    let src_op = "\
struct Ext { int n; };
int operator+(Ext a, long b) { return a.n + int(b) + 100; }
namespace legacy::detail { int operator+(Ext a, int b) { return a.n + b; } }
namespace legacy::detail { int use(Ext a) { return a + 22; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use(Ext{20}) != 42; }
";
    let edit_op = src_op
        .replacen(
            "namespace legacy::detail { int use(Ext",
            "namespace acme::detail { int use(Ext",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::use(", "acme::detail::use(", 1);

    let src_rewritten_neq = "\
struct Ext { int n; operator int() const { return n; } };
namespace legacy::detail { bool operator==(Ext a, Ext b) { return a.n != b.n; } }
namespace legacy::detail { bool use(Ext a, Ext b) { return a != b; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return !legacy::detail::use(Ext{1}, Ext{1}); }
";
    let edit_rewritten_neq = src_rewritten_neq
        .replacen(
            "namespace legacy::detail { bool use(Ext",
            "namespace acme::detail { bool use(Ext",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::use(", "acme::detail::use(", 1);

    let src_rewritten_lt = "\
struct Ord { int n; operator int() const { return n; } };
namespace legacy::detail { int operator<=>(Ord a, Ord b) { return b.n - a.n; } }
namespace legacy::detail { bool use(Ord a, Ord b) { return a < b; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return !legacy::detail::use(Ord{5}, Ord{1}); }
";
    let edit_rewritten_lt = src_rewritten_lt
        .replacen(
            "namespace legacy::detail { bool use(Ord",
            "namespace acme::detail { bool use(Ord",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::use(", "acme::detail::use(", 1);

    for (label, source, edited) in [
        ("sel-op-plus", src_op, edit_op.as_str()),
        ("sel-rewritten-neq", src_rewritten_neq, edit_rewritten_neq.as_str()),
        ("sel-rewritten-lt", src_rewritten_lt, edit_rewritten_lt.as_str()),
    ] {
        assert_silent_change_and_refuse(label, source, edited, 1, RequalReason::HiddenEntity);
    }
}

/// WP-4780 (`[temp.dep.candidate]`, `[basic.lookup.unqual]`,
/// `[over.match.oper]/3`): dependent unqualified calls, dependent C++20
/// rewritten operators, and macro-spelled dependent calls (including
/// token-pasted macros) inside a selected opening that can bind to retained
/// declarations must refuse with `DependentName`; clang 19/22 confirm silent
/// runtime changes (`orig=0`, `edited=1`).
#[test]
fn wp4780_in_place_refuses_selected_dependent_and_macro_uses() {
    let src_dep_call = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { template<class T> int wrap(T x) { return helper(x); } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::wrap(42) != 42; }
";
    let src_dep_neq = "\
struct Ext { int n; operator int() const { return n; } };
namespace legacy::detail { bool operator==(Ext a, Ext b) { return a.n != b.n; } }
namespace legacy::detail { template<class T> bool wrap(T a, T b) { return a != b; } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return !legacy::detail::wrap(Ext{1}, Ext{1}); }
";
    let src_dep_macro = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
#define CALL_SEL(x) helper(x)
namespace legacy::detail { template<class T> int wrap(T x) { return CALL_SEL(x); } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::wrap(42) != 42; }
";
    let src_dep_paste = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
#define PASTE_SEL(a, b) a##b
namespace legacy::detail { template<class T> int wrap(T x) { return PASTE_SEL(hel, per)(x); } int anchor(); }
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::wrap(42) != 42; }
";
    for (label, source) in [
        ("sel-dep-call", src_dep_call),
        ("sel-dep-neq", src_dep_neq),
        ("sel-dep-macro", src_dep_macro),
        ("sel-dep-paste", src_dep_paste),
    ] {
        let edited = source
            .replacen(
                "namespace legacy::detail { template<class T>",
                "namespace acme::detail { template<class T>",
                1,
            )
            .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
            .replacen("legacy::detail::wrap(", "acme::detail::wrap(", 1);
        assert_silent_change_and_refuse(label, source, &edited, 1, RequalReason::DependentName);
    }
}

/// WP-4780 positive controls (`[basic.lookup.unqual]`, `[dcl.link]/6-7`):
/// selected code calling other selected declarations (inline and out-of-line),
/// unrelated templates inside selected openings, C-language-linkage entities
/// retained on both sides, and explicitly qualified `legacy::detail::kept()`
/// calls all continue to certify and run with exit 0 under clang 19 and 22.
#[test]
fn wp4780_in_place_positive_controls_selected_only_and_c_linkage_certify() {
    // Note: `using namespace moved_sub;` lives at block scope inside the moved
    // opening (`sel_sub`); narrowing WP-4781's coarse namespace-scope moved
    // `using` leak rule for moved-only out-of-line bodies is tracked in WP-4800.
    let source = "\
extern \"C\" int shared_c_helper(int x) { return x; }
int outer_fn(int x) { return x + 1; }
namespace legacy::detail {
  extern \"C\" int shared_c_helper(int);
  int stayed_only() { return 10; }
}
namespace legacy::detail {
  extern \"C\" int shared_c_helper(int);
  struct Moved { int n; };
  int sel_helper(int x) { return x; }
  namespace moved_sub { int s() { return 2; } }
  int sel_sub() { using namespace moved_sub; return s(); }
  template<class T> int id_tmpl(T x) { return outer_fn(x); }
  int use_all();
  int anchor();
}
int legacy::detail::use_all() {
  Moved m{sel_helper(10)};
  return m.n + sel_sub() + shared_c_helper(10) + id_tmpl(9) + legacy::detail::stayed_only() - 10;
}
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::use_all() != 32; }
";
    let edited = source
        .replacen(
            "namespace legacy::detail {\n  extern \"C\" int shared_c_helper(int);\n  struct Moved",
            "namespace acme::detail {\n  extern \"C\" int shared_c_helper(int);\n  struct Moved",
            1,
        )
        .replacen("int legacy::detail::use_all", "int ::acme::detail::use_all", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::use_all()", "acme::detail::use_all()", 1);

    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            for decl in ["legacy::detail::use_all", "legacy::detail::anchor"] {
                let id = redecl_row(fe, source, decl);
                assert_eq!(
                    respell_out_of_line_in_place(&session, id, &[chosen], acme),
                    Ok(vec![acme, detail]),
                    "positive control {decl} c{compat} out_of_line"
                );
                for form in FORMS {
                    assert!(
                        respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form)
                            .is_ok(),
                        "positive control {decl} c{compat} {form:?}"
                    );
                }
            }
        });
        if let Some(rc) = run_clang_exit_code(&sources, compat, "wp4780-pos-orig", source) {
            assert_eq!(rc, 0, "positive control c{compat} orig");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, "wp4780-pos-edit", &edited) {
            assert_eq!(rc, 0, "positive control c{compat} edited");
        }
    }
}

/// WP-4780 (`[temp.spec.partial.general]`, `[basic.lookup.unqual]`):
/// out-of-line class-template and variable-template partial specializations of
/// a moved primary template inherit the selected side and refuse uses of
/// retained declarations.
#[test]
fn wp4780_in_place_ool_partial_spec_selected_side_refused() {
    // 1. Selected-side class-template OOL partial spec calling retained helper(42).
    let sel_class_call = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int x) { return x; } }
namespace legacy::detail { template<class T> struct Box { int m() { return 0; } }; int anchor(); }
template<class T> struct legacy::detail::Box<T*> { int m() { return helper(42); } };
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box<int*>{}.m() != 42; }
";
    let sel_class_call_edit = sel_class_call
        .replacen(
            "namespace legacy::detail { template<class T>",
            "namespace acme::detail { template<class T>",
            1,
        )
        .replacen("struct legacy::detail::Box<T*>", "struct acme::detail::Box<T*>", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::Box<int*>", "acme::detail::Box<int*>", 1);
    assert_silent_change_and_refuse(
        "sel-ool-class-partial-call",
        sel_class_call,
        &sel_class_call_edit,
        1,
        RequalReason::QualifierUnstable,
    );

    // 2. Selected-side variable-template OOL partial spec calling retained helper(42).
    let sel_var_call = "\
constexpr int helper(long x) { return int(x) + 100; }
namespace legacy::detail { constexpr int helper(int x) { return x; } }
namespace legacy::detail { template<class T> constexpr int vt = 0; int anchor(); }
template<class T> constexpr int legacy::detail::vt<T*> = helper(42);
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::vt<int*> != 42; }
";
    let sel_var_call_edit = sel_var_call
        .replacen(
            "namespace legacy::detail { template<class T>",
            "namespace acme::detail { template<class T>",
            1,
        )
        .replacen("legacy::detail::vt<T*>", "acme::detail::vt<T*>", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::vt<int*>", "acme::detail::vt<int*>", 1);
    assert_silent_change_and_refuse(
        "sel-ool-var-partial-call",
        sel_var_call,
        &sel_var_call_edit,
        1,
        RequalReason::QualifierUnstable,
    );

    // 3. Selected-side class-template OOL partial spec referencing a retained type.
    let sel_class_type = "\
struct Kept { static constexpr int v = 100; };
namespace legacy::detail { struct Kept { static constexpr int v = 42; }; }
namespace legacy::detail { template<class T> struct Box { static constexpr int v = 0; }; int anchor(); }
template<class T> struct legacy::detail::Box<T*> { static constexpr int v = Kept::v; };
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box<int*>::v != 42; }
";
    let sel_class_type_edit = sel_class_type
        .replacen(
            "namespace legacy::detail { template<class T>",
            "namespace acme::detail { template<class T>",
            1,
        )
        .replacen("struct legacy::detail::Box<T*>", "struct acme::detail::Box<T*>", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::Box<int*>", "acme::detail::Box<int*>", 1);
    assert_silent_change_and_refuse(
        "sel-ool-class-partial-type",
        sel_class_type,
        &sel_class_type_edit,
        1,
        RequalReason::QualifierUnstable,
    );
}

/// WP-4780 (`[temp.spec.partial.general]`, `[basic.lookup.unqual]`):
/// out-of-line partial specializations of retained class/variable templates
/// inherit the retained side and refuse calls to moved declarations, while an
/// OOL partial specialization of a moved template whose body only references
/// moved or unrelated declarations still certifies.
#[test]
fn wp4780_in_place_ool_partial_spec_retained_side_and_positive_control() {
    // 1. Retained-side class-template OOL partial spec calling moved helper(42).
    let ret_class_call = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { template<class T> struct Box { int m() { return 0; } }; }
namespace legacy::detail { int helper(int x) { return x; } int anchor(); }
template<class T> struct legacy::detail::Box<T*> { int m() { return helper(42); } };
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box<int*>{}.m() != 42; }
";
    let ret_class_call_edit = ret_class_call
        .replacen("namespace legacy::detail { int helper", "namespace acme::detail { int helper", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
    assert_silent_change_and_refuse(
        "ret-ool-class-partial-call",
        ret_class_call,
        &ret_class_call_edit,
        1,
        RequalReason::QualifierUnstable,
    );

    // 2. Retained-side variable-template OOL partial spec calling moved helper(42).
    let ret_var_call = "\
constexpr int helper(long x) { return int(x) + 100; }
namespace legacy::detail { template<class T> constexpr int vt = 0; }
namespace legacy::detail { constexpr int helper(int x) { return x; } int anchor(); }
template<class T> constexpr int legacy::detail::vt<T*> = helper(42);
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::vt<int*> != 42; }
";
    let ret_var_call_edit = ret_var_call
        .replacen(
            "namespace legacy::detail { constexpr int helper",
            "namespace acme::detail { constexpr int helper",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
    assert_silent_change_and_refuse(
        "ret-ool-var-partial-call",
        ret_var_call,
        &ret_var_call_edit,
        1,
        RequalReason::QualifierUnstable,
    );

    // 3. Positive control: OOL partial spec of a moved template whose body only
    //    uses moved or unrelated declarations still certifies.
    let pos_source = "\
int outer_fn(int x) { return x + 1; }
namespace legacy::detail { int stayed_unused() { return 99; } }
namespace legacy::detail {
  int moved_helper(int x) { return x; }
  template<class T> struct Box { int m() { return 0; } };
  int anchor();
}
template<class T> struct legacy::detail::Box<T*> {
  int m() { return moved_helper(41) + outer_fn(0); }
};
int legacy::detail::anchor() { return 0; }
int main() { return legacy::detail::Box<int*>{}.m() != 42; }
";
    let pos_edited = pos_source
        .replacen(
            "namespace legacy::detail {\n  int moved_helper",
            "namespace acme::detail {\n  int moved_helper",
            1,
        )
        .replacen("struct legacy::detail::Box<T*>", "struct acme::detail::Box<T*>", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::Box<int*>", "acme::detail::Box<int*>", 1);

    let sources = Sources::new("", pos_source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let id = redecl_row(fe, pos_source, "legacy::detail::anchor");
            assert_eq!(
                respell_out_of_line_in_place(&session, id, &[chosen], acme),
                Ok(vec![acme, detail]),
                "ool partial positive control c{compat}"
            );
            for form in FORMS {
                assert!(
                    respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form)
                        .is_ok(),
                    "ool partial positive control c{compat} {form:?}"
                );
            }
        });
        if let Some(rc) = run_clang_exit_code(&sources, compat, "wp4780-ool-pos-orig", pos_source) {
            assert_eq!(rc, 0, "ool partial positive control c{compat} orig");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, "wp4780-ool-pos-edit", &pos_edited)
        {
            assert_eq!(rc, 0, "ool partial positive control c{compat} edited");
        }
    }
}
