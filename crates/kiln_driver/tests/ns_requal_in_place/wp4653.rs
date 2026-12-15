//! WP-4653: use-site checks for in-place qualifier split projections
//! (`[basic.scope.namespace]`, `[namespace.memdef]`, `[basic.lookup.qual]`,
//! `[basic.lookup.argdep]`, `[over.match.oper]`, `[temp.dep.candidate]`,
//! `[dcl.link]`).

use std::process::Command;

use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_member_declarator_in_place, respell_namespace_declarator_in_place,
    respell_out_of_line_in_place,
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

fn ref_at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, role: RefRole) -> WrittenRefId {
    let offset = u32::try_from(source.find(needle).unwrap()).unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), offset);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} at `{needle}`"))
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

struct RefusalCase<'a> {
    label: &'a str,
    source: &'a str,
    decl_anchor: &'a str,
    sel_nth: usize,
    forms: &'a [MemberDeclaratorForm],
    expected: RequalReason,
}

fn assert_in_place_refuses(sources: &Sources, compat: &str, case: &RefusalCase<'_>) {
    sources.check(compat, |fe| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let chosen = opening_nth(fe, "detail", case.sel_nth);
        let acme = ast.symbols().intern("acme");
        let terminal = redecl_row(fe, case.source, case.decl_anchor);
        assert_eq!(
            respell_out_of_line_in_place(&session, terminal, &[chosen], acme),
            Err(case.expected.clone()),
            "{} c{compat} out_of_line",
            case.label
        );
        for &form in case.forms {
            assert_eq!(
                respell_namespace_declarator_in_place(&session, terminal, &[chosen], acme, form),
                Err(case.expected.clone()),
                "{} c{compat} {form:?}",
                case.label
            );
        }
    });
}

fn assert_silent_change_and_refuse(case: &RefusalCase<'_>, edited: &str) {
    let sources = Sources::new("", case.source);
    for compat in ["19", "22"] {
        if let Some(rc) =
            run_clang_exit_code(&sources, compat, &format!("{}-orig", case.label), case.source)
        {
            assert_eq!(rc, 0, "{} c{compat}: original must return 0", case.label);
        }
        if let Some(rc) =
            run_clang_exit_code(&sources, compat, &format!("{}-edit", case.label), edited)
        {
            assert_ne!(rc, 0, "{} c{compat}: naive rename silently changed meaning", case.label);
        }
        assert_in_place_refuses(&sources, compat, case);
    }
}

/// WP-4653 (`[basic.lookup.argdep]`, `[over.match.oper]/3`): ADL from a
/// retained associated namespace (both function calls and overloaded operators,
/// and the reverse split where an associated class moves while its ADL callee
/// stays) must refuse in-place opening renames with `HiddenEntity`; clang 19/22
/// confirm the unguarded rename silently changes runtime results.
#[test]
fn wp4653_in_place_refuses_adl_from_retained_associated_namespace() {
    let src_fn = "\
int hash_value(long x) { return int(x) + 100; }
namespace legacy::detail {
  struct Kept { int n; operator long() const { return n; } };
}
namespace legacy::detail {
  int hash_value(legacy::detail::Kept);
}
int legacy::detail::hash_value(legacy::detail::Kept a) { return a.n; }
namespace legacy::detail {
  int use_in_retained(Kept k) { return hash_value(k); }
}
int main() { return legacy::detail::use_in_retained(legacy::detail::Kept{42}) != 42; }
";
    let edited_fn = src_fn
        .replacen(
            "namespace legacy::detail {\n  int hash_value",
            "namespace acme::detail {\n  int hash_value",
            1,
        )
        .replacen("int legacy::detail::hash_value", "int ::acme::detail::hash_value", 1);

    let src_op = "\
namespace legacy::detail { struct Kept { int n; }; }
legacy::detail::Kept &operator+=(legacy::detail::Kept &a, long b) { a.n += int(b) + 100; return a; }
namespace legacy::detail {
  legacy::detail::Kept &operator+=(legacy::detail::Kept &, int);
}
legacy::detail::Kept &legacy::detail::operator+=(legacy::detail::Kept &a, int b) { a.n += b; return a; }
int main() { legacy::detail::Kept k{41}; k += 1; return k.n != 42; }
";
    let edited_op = src_op
        .replacen(
            "namespace legacy::detail {\n  legacy::detail::Kept &operator+=",
            "namespace acme::detail {\n  legacy::detail::Kept &operator+=",
            1,
        )
        .replacen(
            "legacy::detail::Kept &legacy::detail::operator+=",
            "legacy::detail::Kept &(::acme::detail::operator+=)",
            1,
        );

    let src_rev = "\
int hash_value(long x) { return int(x) + 100; }
namespace legacy::detail {
  struct Number { int n; operator long() const { return n; } };
  int touch(int);
}
int legacy::detail::touch(int x) { return x; }
namespace legacy::detail {
  template<class T> int hash_value(T a) { return a.n; }
}
int main() { return hash_value(legacy::detail::Number{42}) != 42; }
";
    let edited_rev = src_rev
        .replacen(
            "namespace legacy::detail {\n  struct Number",
            "namespace acme::detail {\n  struct Number",
            1,
        )
        .replacen("int legacy::detail::touch", "int ::acme::detail::touch", 1)
        .replacen("legacy::detail::Number{42}", "acme::detail::Number{42}", 1);

    for (label, source, edited, decl_anchor, sel_nth, forms) in [
        ("adl-fn", src_fn, edited_fn.as_str(), "legacy::detail::hash_value", 1, &FORMS[..]),
        ("adl-op", src_op, edited_op.as_str(), "legacy::detail::operator+=", 1, &[Unrooted]),
        ("adl-rev", src_rev, edited_rev.as_str(), "legacy::detail::touch", 0, &FORMS[..]),
    ] {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source)
            {
                assert_eq!(rc, 0, "{label} c{compat}: original must return 0");
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-edit"), edited)
            {
                assert_ne!(rc, 0, "{label} c{compat}: naive rename silently changed meaning");
            }
            assert_in_place_refuses(
                &sources,
                compat,
                &RefusalCase {
                    label,
                    source,
                    decl_anchor,
                    sel_nth,
                    forms,
                    expected: RequalReason::HiddenEntity,
                },
            );
        }
    }
}

/// WP-4653 (`[basic.scope.namespace]`, `[basic.lookup.qual]`,
/// `[temp.dep.candidate]`): qualified old-path uses, unqualified uses,
/// dependent calls, and dangling `using namespace` directives in retained
/// openings that depend on moved declarations refuse in-place opening renames;
/// clang 19/22 reject the unguarded edits.
#[test]
fn wp4653_in_place_refuses_qualified_old_path_and_unqualified_uses_in_retained_openings() {
    let cases = [
        (
            "qual-old-path-call",
            "namespace legacy::detail { int helper(int); }\n\
             int legacy::detail::helper(int x) { return x; }\n\
             namespace legacy::detail { int fixed() { return legacy::detail::helper(42); } }\n",
            RequalReason::QualifierUnstable,
            Some("no member named 'helper'"),
        ),
        (
            "qual-old-path-using",
            "namespace legacy::detail { int helper(int); }\n\
             int legacy::detail::helper(int x) { return x; }\n\
             namespace legacy::detail { namespace inner { using legacy::detail::helper; } }\n",
            RequalReason::QualifierUnstable,
            Some("no member named 'helper'"),
        ),
        (
            "unqual-use-in-retained",
            "namespace legacy::detail { int helper(int); }\n\
             int legacy::detail::helper(int x) { return x; }\n\
             namespace legacy::detail { int fixed() { return helper(42); } }\n",
            RequalReason::QualifierUnstable,
            Some("undeclared identifier 'helper'"),
        ),
        (
            "dep-call-in-retained",
            "namespace legacy::detail { int helper(int); }\n\
             int legacy::detail::helper(int x) { return x; }\n\
             namespace legacy::detail { template<class T> int wrap(T x) { return helper(x); } }\n",
            RequalReason::DependentName,
            None,
        ),
        (
            "udir-moved-sub-in-retained",
            "namespace legacy::detail { namespace sub { int x() { return 1; } } int helper(int); }\n\
             int legacy::detail::helper(int x) { return x; }\n\
             namespace legacy::detail { using namespace sub; }\n",
            RequalReason::QualifierUnstable,
            Some("expected namespace name"),
        ),
    ];
    for (label, source, expected, clang_err) in cases {
        let sources = Sources::new("", source);
        let edited = source
            .replacen("namespace legacy::detail {", "namespace acme::detail {", 1)
            .replacen("int legacy::detail::helper", "int ::acme::detail::helper", 1);
        for compat in ["19", "22"] {
            if let Some(err) = clang_err {
                clang(
                    &sources,
                    compat,
                    &format!("{edited}\nint main() {{ return 0; }}\n"),
                    Some(err),
                );
            }
            assert_in_place_refuses(
                &sources,
                compat,
                &RefusalCase {
                    label,
                    source,
                    decl_anchor: "legacy::detail::helper",
                    sel_nth: 0,
                    forms: &FORMS,
                    expected: expected.clone(),
                },
            );
        }
    }
}

/// WP-4653 (`[basic.lookup.qual]`, `[namespace.memdef]/2`):
/// `respell_member_declarator_in_place` refuses when a retained opening holds a
/// qualified old-path reference to the moved class.
#[test]
fn wp4653_in_place_member_refuses_qualified_old_path_in_retained_opening() {
    let member_src = "\
namespace legacy::detail { struct Box { int get(); }; }
int legacy::detail::Box::get() { return 42; }
namespace legacy::detail { int use_box() { legacy::detail::Box b; return b.get(); } }
";
    let sources = Sources::new("", member_src);
    let member_edited = member_src
        .replacen("namespace legacy::detail { struct Box", "namespace acme::detail { struct Box", 1)
        .replacen("int legacy::detail::Box::get", "int ::acme::detail::Box::get", 1);
    for compat in ["19", "22"] {
        clang(
            &sources,
            compat,
            &format!("{member_edited}\nint main() {{ return 0; }}\n"),
            Some("Box"),
        );
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 0);
            let acme = ast.symbols().intern("acme");
            let terminal = row(fe, member_src, "Box::get");
            for form in FORMS {
                assert_eq!(
                    respell_member_declarator_in_place(&session, terminal, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "member c{compat} {form:?}"
                );
            }
        });
    }
}

/// WP-4653 positive control (`[basic.lookup.argdep]`, `[over.match.oper]/3`,
/// `[basic.lookup.qual]`): when moved types and their ADL callees/operators
/// move together in `selected`, and retained openings only use retained
/// entities (both qualified old-path and retained-side ADL), in-place admission
/// certifies and the edited program compiles and runs under clang 19 and 22.
#[test]
fn wp4653_in_place_same_side_adl_and_retained_only_uses_certify_and_run() {
    let source = "\
namespace legacy::detail {
  struct Retained { int n; };
  inline int stay_tag(Retained r) { return r.n; }
  inline int fixed() { return legacy::detail::stay_tag(Retained{10}) + stay_tag(Retained{2}); }
}
namespace legacy::detail {
  struct Number { int n; };
  Number &operator+=(Number &, long);
  int hash_value(Number);
}
legacy::detail::Number &legacy::detail::operator+=(legacy::detail::Number &a, long b) { a.n += int(b); return a; }
int legacy::detail::hash_value(legacy::detail::Number a) { return a.n; }
int main() {
  legacy::detail::Number x{20};
  x += 10L;
  return (hash_value(x) + legacy::detail::fixed()) != 42;
}
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let hash_id = row(fe, source, "legacy::detail::hash_value");
            let op_id = row(fe, source, "legacy::detail::operator+=");
            assert_eq!(
                respell_out_of_line_in_place(&session, hash_id, &[chosen], acme),
                Ok(vec![acme, detail])
            );
            assert_eq!(
                respell_out_of_line_in_place(&session, op_id, &[chosen], acme),
                Ok(vec![acme, detail])
            );
            assert!(
                respell_namespace_declarator_in_place(&session, op_id, &[chosen], acme, Unrooted)
                    .is_ok(),
                "operator+= c{compat} Unrooted"
            );
            for form in FORMS {
                assert!(
                    respell_namespace_declarator_in_place(&session, hash_id, &[chosen], acme, form)
                        .is_ok(),
                    "hash_value c{compat} {form:?}"
                );
            }
        });
        let edited = source
            .replacen(
                "namespace legacy::detail {\n  struct Number",
                "namespace acme::detail {\n  struct Number",
                1,
            )
            .replace("legacy::detail::Number", "acme::detail::Number")
            .replacen("legacy::detail::operator+=", "::acme::detail::operator+=", 1)
            .replacen("legacy::detail::hash_value", "::acme::detail::hash_value", 1);
        clang(&sources, compat, &edited, None);
    }
}

/// WP-4653 (`[basic.lookup.qual]`, `[namespace.memdef]/2`): under
/// `RequalSession::with_retained_openings`, querying a namespace `RefRole::Nns`
/// prefix row (`legacy` or `detail`) of a qualified old-path use
/// (`legacy::detail::moved()`, `legacy::detail::Helper::get()`,
/// `void legacy::detail::moved_def() {}`) checks the first non-namespace member
/// step and refuses `QualifierUnstable` when that member moved, while keeping
/// retained uses and `using namespace legacy::detail;` certified.
#[test]
fn wp4653_split_session_nns_prefix_checks_member_step() {
    let source = "\
namespace legacy::detail {
  int moved() { return 1; }
  struct Helper { static int get() { return 2; } };
  void moved_def();
}
namespace legacy::detail {
  int stayed() { return 3; }
  int use_moved() { return legacy::detail::moved(); }
  int use_helper() { return legacy::detail::Helper::get(); }
  int use_stayed() { return legacy::detail::stayed(); }
}
void legacy::detail::moved_def() {}
using namespace legacy::detail;
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let chosen = opening_nth(fe, "detail", 0);
            let acme = ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[chosen],
                acme,
                &[],
            )
            .unwrap();
            let moved_detail = ref_at(fe, source, "detail::moved()", RefRole::Nns);
            let moved_legacy = ref_at(fe, source, "legacy::detail::moved()", RefRole::Nns);
            let helper_detail = ref_at(fe, source, "detail::Helper::get()", RefRole::Nns);
            let helper_legacy = ref_at(fe, source, "legacy::detail::Helper::get()", RefRole::Nns);
            let stayed_detail = ref_at(fe, source, "detail::stayed()", RefRole::Nns);
            let stayed_legacy = ref_at(fe, source, "legacy::detail::stayed()", RefRole::Nns);
            let def_detail = ref_at(fe, source, "detail::moved_def()", RefRole::Nns);
            let udir_legacy = ref_at(fe, source, "legacy::detail;", RefRole::Nns);

            for bad in [moved_detail, moved_legacy, helper_detail, helper_legacy, def_detail] {
                assert_eq!(
                    respell_admissible(&session, bad, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat}: unchanged Nns prefix for moved member must refuse"
                );
            }
            for ok in [stayed_detail, stayed_legacy, udir_legacy] {
                assert_eq!(
                    respell_admissible(&session, ok, 0, tu, false),
                    Ok(vec![]),
                    "c{compat}: unchanged Nns prefix for retained member/udir must certify"
                );
            }
            let moved_call = ref_at(fe, source, "moved();", RefRole::Expr);
            let helper_class = ref_at(fe, source, "Helper::get()", RefRole::Nns);
            let moved_def = redecl_row(fe, source, "legacy::detail::moved_def");
            let detail = ast.symbols().intern("detail");
            let acme_detail = session.projected_ref_owner(moved_call).unwrap();
            assert_eq!(
                respell_admissible(&session, moved_call, 2, acme_detail, false),
                Ok(vec![acme, detail])
            );
            assert_eq!(
                respell_admissible(&session, helper_class, 2, acme_detail, false),
                Ok(vec![acme, detail])
            );
            assert_eq!(
                respell_admissible(&session, moved_def, 0, tu, false),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// WP-4653 (`[dcl.link]`, `[basic.scope.namespace]`): an unselected opening
/// inside `extern "C" { ... }` (or nested `extern "C" { extern "C++" { ... } }`)
/// still counts as a retained opening of the split root, so uses inside it of
/// moved entities must refuse; clang 19/22 confirm the unguarded rename
/// silently changes runtime results.
#[test]
fn wp4653_in_place_refuses_retained_opening_inside_extern_c() {
    let cases = [
        (
            "extern-c-direct",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
extern \"C\" { namespace legacy::detail { struct S { int f() { return helper(42); } }; } }
int main() { return legacy::detail::S{}.f() != 42; }
",
        ),
        (
            "extern-c-nested-cxx",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
extern \"C\" { extern \"C++\" { namespace legacy::detail { struct S { int f() { return helper(42); } }; } } }
int main() { return legacy::detail::S{}.f() != 42; }
",
        ),
    ];
    for (label, source) in cases {
        let sources = Sources::new("", source);
        let edited = source
            .replacen("namespace legacy::detail {", "namespace acme::detail {", 1)
            .replacen("int legacy::detail::helper", "int ::acme::detail::helper", 1)
            .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source)
            {
                assert_eq!(rc, 0, "{label} c{compat}: original must return 0");
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-edit"), &edited)
            {
                assert_ne!(rc, 0, "{label} c{compat}: naive rename silently changed meaning");
            }
            assert_in_place_refuses(
                &sources,
                compat,
                &RefusalCase {
                    label,
                    source,
                    decl_anchor: "legacy::detail::anchor",
                    sel_nth: 0,
                    forms: &FORMS,
                    expected: RequalReason::QualifierUnstable,
                },
            );
        }
    }
}

/// WP-4653 (`[temp.dep.candidate]`, `[basic.lookup.argdep]`,
/// `[over.match.oper]/3-4`): TU-scope templates performing dependent
/// unqualified calls or overloaded operators (including C++20 rewritten
/// comparisons and reverse splits) must refuse when a split ADL-associated
/// namespace group under the renamed root declares a matching callable or
/// operator; clang 19/22 confirm silent runtime changes.
#[test]
fn wp4653_in_place_refuses_tu_wide_dependent_adl_calls_and_operators() {
    let src_call = "\
int hash_value(long x) { return int(x) + 100; }
namespace legacy::detail { struct Kept { int n; operator long() const { return n; } }; }
namespace legacy::detail { int hash_value(legacy::detail::Kept); int anchor(); }
int legacy::detail::hash_value(legacy::detail::Kept k) { return k.n; }
int legacy::detail::anchor() { return 0; }
template<class T> int h(T t) { return hash_value(t); }
int main() { return h(legacy::detail::Kept{42}) != 42; }
";
    let edit_call = src_call
        .replacen(
            "namespace legacy::detail { int hash_value",
            "namespace acme::detail { int hash_value",
            1,
        )
        .replacen("int legacy::detail::hash_value", "int ::acme::detail::hash_value", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);

    let src_op = "\
namespace legacy::detail { struct Kept { int n; }; }
legacy::detail::Kept &operator+=(legacy::detail::Kept &a, long b) { a.n += int(b) + 100; return a; }
namespace legacy::detail { legacy::detail::Kept &operator+=(legacy::detail::Kept &, int); int anchor(); }
legacy::detail::Kept &legacy::detail::operator+=(legacy::detail::Kept &a, int b) { a.n += b; return a; }
int legacy::detail::anchor() { return 0; }
template<class T> int bump(T t) { t += 1; return t.n; }
int main() { return bump(legacy::detail::Kept{41}) != 42; }
";
    let edit_op = src_op
        .replacen(
            "namespace legacy::detail { legacy::detail::Kept &operator+=",
            "namespace acme::detail { legacy::detail::Kept &operator+=",
            1,
        )
        .replacen(
            "legacy::detail::Kept &legacy::detail::operator+=",
            "legacy::detail::Kept &(::acme::detail::operator+=)",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);

    let src_rewritten = "\
namespace legacy::detail { struct Kept { int n; operator int() const { return n; } }; }
namespace legacy::detail { bool operator==(legacy::detail::Kept a, legacy::detail::Kept b); int anchor(); }
bool legacy::detail::operator==(legacy::detail::Kept a, legacy::detail::Kept b) { return a.n != b.n; }
int legacy::detail::anchor() { return 0; }
template<class T> bool differ(T a, T b) { return a != b; }
int main() { return !differ(legacy::detail::Kept{1}, legacy::detail::Kept{1}); }
";
    let edit_rewritten = src_rewritten
        .replacen(
            "namespace legacy::detail { bool operator==",
            "namespace acme::detail { bool operator==",
            1,
        )
        .replacen("bool legacy::detail::operator==", "bool (::acme::detail::operator==)", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);

    let src_rev = "\
int hash_value(long x) { return int(x) + 100; }
namespace legacy::detail { struct Number { int n; operator long() const { return n; } }; int anchor(); }
int legacy::detail::anchor() { return 0; }
namespace legacy::detail { template<class T> int hash_value(T a) { return a.n; } }
template<class T> int h(T t) { return hash_value(t); }
int main() { return h(legacy::detail::Number{42}) != 42; }
";
    let edit_rev = src_rev
        .replacen(
            "namespace legacy::detail { struct Number",
            "namespace acme::detail { struct Number",
            1,
        )
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1)
        .replacen("legacy::detail::Number{42}", "acme::detail::Number{42}", 1);

    for (label, source, edited, sel_nth) in [
        ("tu-dep-call", src_call, edit_call.as_str(), 1usize),
        ("tu-dep-op", src_op, edit_op.as_str(), 1usize),
        ("tu-dep-rewritten", src_rewritten, edit_rewritten.as_str(), 1usize),
        ("tu-dep-rev", src_rev, edit_rev.as_str(), 0usize),
    ] {
        assert_silent_change_and_refuse(
            &RefusalCase {
                label,
                source,
                decl_anchor: "legacy::detail::anchor",
                sel_nth,
                forms: &FORMS,
                expected: RequalReason::DependentName,
            },
            edited,
        );
    }
}

/// WP-4653 positive control (`[temp.dep.candidate]`, `[basic.lookup.argdep]`):
/// a TU-scope template performing dependent calls and operators whose names are
/// not declared under any split namespace group of the renamed root still
/// certifies cleanly.
#[test]
fn wp4653_in_place_allows_unrelated_tu_scope_dependent_templates() {
    let source = "\
int unrelated_fn(int x) { return x + 1; }
namespace legacy::detail { int kept() { return 1; } }
namespace legacy::detail { int moved(); }
int legacy::detail::moved() { return 41; }
template<class T> int wrap(T x) { return unrelated_fn(x) + (x - 1); }
int main() { return (wrap(1) + legacy::detail::moved() - 1) != 42; }
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let moved = redecl_row(fe, source, "legacy::detail::moved");
            assert_eq!(
                respell_out_of_line_in_place(&session, moved, &[chosen], acme),
                Ok(vec![acme, detail])
            );
        });
    }
}

/// WP-4653 (`[temp.dep.candidate]`, `[basic.scope.namespace]`,
/// `[basic.lookup.argdep]`): macro-spelled dependent calls and operators (both
/// inside retained openings and inside TU-scope templates, including
/// token-pasted macros) never fail open when `editable_file_range` is `None`
/// and refuse with `DependentName`; clang 19/22 confirm silent runtime changes.
#[test]
fn wp4653_in_place_refuses_macro_spelled_dependent_uses() {
    let src_retained_macro = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
#define CALL(x) helper(x)
namespace legacy::detail { template<class T> int wrap(T x) { return CALL(x); } }
int main() { return legacy::detail::wrap(42) != 42; }
";
    let src_retained_paste = "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
#define PASTE(a, b) a##b
namespace legacy::detail { template<class T> int wrap(T x) { return PASTE(hel, per)(x); } }
int main() { return legacy::detail::wrap(42) != 42; }
";
    let src_tu_macro = "\
int hash_value(long x) { return int(x) + 100; }
namespace legacy::detail { struct Kept { int n; operator long() const { return n; } }; }
namespace legacy::detail { int hash_value(legacy::detail::Kept); int anchor(); }
int legacy::detail::hash_value(legacy::detail::Kept k) { return k.n; }
int legacy::detail::anchor() { return 0; }
#define DO_HASH(x) hash_value(x)
template<class T> int wrap(T x) { return DO_HASH(x); }
int main() { return wrap(legacy::detail::Kept{42}) != 42; }
";
    let edit_tu_macro = src_tu_macro
        .replacen(
            "namespace legacy::detail { int hash_value",
            "namespace acme::detail { int hash_value",
            1,
        )
        .replacen("int legacy::detail::hash_value", "int ::acme::detail::hash_value", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);

    for (label, source, edited_opt, sel_nth) in [
        ("macro-retained", src_retained_macro, None, 0usize),
        ("macro-paste-retained", src_retained_paste, None, 0usize),
        ("macro-tu-adl", src_tu_macro, Some(edit_tu_macro.as_str()), 1usize),
    ] {
        let sources = Sources::new("", source);
        let edited_owned = source
            .replacen("namespace legacy::detail {", "namespace acme::detail {", 1)
            .replacen("int legacy::detail::helper", "int ::acme::detail::helper", 1)
            .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
        let edited = edited_opt.unwrap_or(edited_owned.as_str());
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-orig"), source)
            {
                assert_eq!(rc, 0, "{label} c{compat}: original must return 0");
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{label}-edit"), edited)
            {
                assert_ne!(rc, 0, "{label} c{compat}: naive rename silently changed meaning");
            }
            assert_in_place_refuses(
                &sources,
                compat,
                &RefusalCase {
                    label,
                    source,
                    decl_anchor: "legacy::detail::anchor",
                    sel_nth,
                    forms: &FORMS,
                    expected: RequalReason::DependentName,
                },
            );
        }
    }
}

/// WP-4653 (`[basic.scope.namespace]`, `[namespace.memdef]/2`): out-of-line
/// definitions at translation-unit scope of retained members (free functions,
/// class member functions, and static data members) perform unqualified lookup
/// in the retained namespace scope and must refuse when they reference moved
/// entities; out-of-line retained definitions using only retained entities
/// still certify and run cleanly under clang 19 and 22.
#[test]
fn wp4653_in_place_out_of_line_retained_definitions() {
    let cases = [
        (
            "ool-retained-fn",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { int kept(); }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
int legacy::detail::kept() { return helper(42); }
int main() { return legacy::detail::kept() != 42; }
",
        ),
        (
            "ool-retained-member",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { struct S { int m(); }; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
int legacy::detail::S::m() { return helper(42); }
int main() { return legacy::detail::S{}.m() != 42; }
",
        ),
        (
            "ool-retained-static-data",
            "\
int helper(long x) { return int(x) + 100; }
namespace legacy::detail { struct S { static int v; }; }
namespace legacy::detail { int helper(int); int anchor(); }
int legacy::detail::helper(int x) { return x; }
int legacy::detail::anchor() { return 0; }
int legacy::detail::S::v = helper(42);
int main() { return legacy::detail::S::v != 42; }
",
        ),
    ];
    for (label, source) in cases {
        let edited = source
            .replacen(
                "namespace legacy::detail { int helper",
                "namespace acme::detail { int helper",
                1,
            )
            .replacen("int legacy::detail::helper", "int ::acme::detail::helper", 1)
            .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
        assert_silent_change_and_refuse(
            &RefusalCase {
                label,
                source,
                decl_anchor: "legacy::detail::anchor",
                sel_nth: 1,
                forms: &FORMS,
                expected: RequalReason::QualifierUnstable,
            },
            &edited,
        );
    }

    let ok_src = "\
namespace legacy::detail { int stayed_helper(int x) { return x; } int kept(); }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return 0; }
int legacy::detail::kept() { return stayed_helper(42); }
int main() { return legacy::detail::kept() != 42; }
";
    let ok_sources = Sources::new("", ok_src);
    let ok_edited = ok_src
        .replacen("namespace legacy::detail { int anchor", "namespace acme::detail { int anchor", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
    for compat in ["19", "22"] {
        ok_sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let anchor = redecl_row(fe, ok_src, "legacy::detail::anchor");
            assert_eq!(
                respell_out_of_line_in_place(&session, anchor, &[chosen], acme),
                Ok(vec![acme, detail])
            );
        });
        if let Some(rc) = run_clang_exit_code(&ok_sources, compat, "ool-ok", &ok_edited) {
            assert_eq!(rc, 0, "ool-ok c{compat}: edited program must return 0");
        }
    }
}

/// WP-4653 (`[temp.dep.candidate]`, `[basic.lookup.argdep]`,
/// `[over.match.oper]/3`): dependent unqualified calls written with an
/// `operator-function-id` (`operator<=>(a, b)`) or `literal-operator-id`
/// resolve their `DeclName` cleanly so unrelated operator calls certify while
/// matching split-ADL operators still refuse with `DependentName`.
#[test]
fn wp4653_in_place_operator_function_id_certifies_and_refuses_selectively() {
    let ok_src = "\
struct P { int n; };
int operator<=>(P a, P b) { return a.n - b.n; }
template<class T> int g(T a, T b) { return operator<=>(a, b); }
namespace legacy::detail { int f0(); }
namespace legacy::detail { int keep(); }
int legacy::detail::f0() { return 1; }
int legacy::detail::keep() { return 2; }
int main() { return (g(P{3}, P{3}) + legacy::detail::f0() + legacy::detail::keep()) != 3; }
";
    let ok_sources = Sources::new("", ok_src);
    for compat in ["19", "22"] {
        ok_sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 0);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let f0 = redecl_row(fe, ok_src, "legacy::detail::f0");
            assert_eq!(
                respell_out_of_line_in_place(&session, f0, &[chosen], acme),
                Ok(vec![acme, detail]),
                "f8-min control c{compat}"
            );
            for form in FORMS {
                assert!(
                    respell_namespace_declarator_in_place(&session, f0, &[chosen], acme, form)
                        .is_ok(),
                    "f8-min control c{compat} {form:?}"
                );
            }
        });
    }

    let bad_src = "\
struct Fallback { int n; };
int operator<=>(Fallback a, Fallback b) { return a.n - b.n + 100; }
namespace legacy::detail { struct Kept { int n; operator Fallback() const { return Fallback{n}; } }; }
namespace legacy::detail { int operator<=>(legacy::detail::Kept, legacy::detail::Kept); int anchor(); }
int legacy::detail::operator<=>(legacy::detail::Kept a, legacy::detail::Kept b) { return a.n - b.n; }
int legacy::detail::anchor() { return 0; }
template<class T> int g(T a, T b) { return operator<=>(a, b); }
int main() { return g(legacy::detail::Kept{5}, legacy::detail::Kept{5}) != 0; }
";
    let bad_edited = bad_src
        .replacen(
            "namespace legacy::detail { int operator<=>",
            "namespace acme::detail { int operator<=>",
            1,
        )
        .replacen("int legacy::detail::operator<=>", "int (::acme::detail::operator<=>)", 1)
        .replacen("int legacy::detail::anchor", "int ::acme::detail::anchor", 1);
    assert_silent_change_and_refuse(
        &RefusalCase {
            label: "f8-min-refusal",
            source: bad_src,
            decl_anchor: "legacy::detail::anchor",
            sel_nth: 1,
            forms: &FORMS,
            expected: RequalReason::DependentName,
        },
        &bad_edited,
    );
}

/// WP-4653 (`[temp.dep.candidate]`, `[basic.lookup.argdep]`): standard library
/// headers (`<utility>` alone and an 8-header bundle including `<vector>`,
/// `<string>`, `<algorithm>`, `<optional>`, `<tuple>`, `<memory>`, and
/// `<functional>`) contain dependent operator-function-ids and template-ids
/// that must not cause spurious `DependentName` refusals on unrelated splits.
#[test]
fn wp4653_in_place_std_headers_certify_split_rename() {
    let cases = [
        (
            "std-utility",
            "\
#include <utility>
namespace legacy::detail { int f0(); }
namespace legacy::detail { int keep(); }
int legacy::detail::f0() { return 1; }
int legacy::detail::keep() { return 2; }
int main() { auto p = std::make_pair(legacy::detail::f0(), legacy::detail::keep()); return p.first + p.second != 3; }
",
        ),
        (
            "std-eight-headers",
            "\
#include <algorithm>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <tuple>
#include <utility>
#include <vector>
namespace legacy::detail { int f0(); }
namespace legacy::detail { int keep(); }
int legacy::detail::f0() { return 1; }
int legacy::detail::keep() { return 2; }
int main() { std::vector<int> v{legacy::detail::f0(), legacy::detail::keep()}; return v.size() != 2; }
",
        ),
    ];
    for (label, source) in cases {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen = opening_nth(fe, "detail", 0);
                let acme = ast.symbols().intern("acme");
                let detail = ast.symbols().intern("detail");
                let f0 = redecl_row(fe, source, "legacy::detail::f0");
                assert_eq!(
                    respell_out_of_line_in_place(&session, f0, &[chosen], acme),
                    Ok(vec![acme, detail]),
                    "{label} c{compat}"
                );
                for form in FORMS {
                    assert!(
                        respell_namespace_declarator_in_place(&session, f0, &[chosen], acme, form)
                            .is_ok(),
                        "{label} c{compat} {form:?}"
                    );
                }
            });
        }
    }
}
