//! WP-4653: use-site checks for in-place qualifier split projections
//! (retained-opening qualified old-path uses, unqualified/dependent uses,
//! split ADL / operator lookups, and `RefRole::Nns` prefix checks on
//! `with_retained_openings` / `with_split_segments`).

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
            Err(case.expected),
            "{} c{compat} out_of_line",
            case.label
        );
        for &form in case.forms {
            assert_eq!(
                respell_namespace_declarator_in_place(&session, terminal, &[chosen], acme, form),
                Err(case.expected),
                "{} c{compat} {form:?}",
                case.label
            );
        }
    });
}

/// WP-4653: ADL from a retained associated namespace (both function calls and
/// overloaded operators, and the reverse split where an associated class moves
/// while its ADL callee stays) must refuse in-place opening renames with
/// `HiddenEntity`; clang 19/22 confirm the unguarded rename silently changes
/// runtime results.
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

/// WP-4653: qualified old-path uses, unqualified uses, and dependent calls in
/// retained openings that depend on moved declarations refuse in-place opening
/// renames; clang 19/22 reject the unguarded edits.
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
                    expected,
                },
            );
        }
    }
}

/// WP-4653: `respell_member_declarator_in_place` refuses when a retained
/// opening holds a qualified old-path reference to the moved class.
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

/// WP-4653 positive control: when moved types and their ADL callees/operators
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

/// WP-4653: under `RequalSession::with_retained_openings`, querying a
/// namespace `RefRole::Nns` prefix row (`legacy` or `detail`) of a qualified
/// old-path use (`legacy::detail::moved()`, `legacy::detail::Helper::get()`,
/// `void legacy::detail::moved_def() {}`) checks the first non-namespace
/// member step and refuses `QualifierUnstable` when that member moved, while
/// keeping retained uses and `using namespace legacy::detail;` certified.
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
