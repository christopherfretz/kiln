//! WP-4984: position-aware `using`-directive visibility for in-place opening
//! splits (`[namespace.udir]/2`, `[temp.dep.candidate]`, `[basic.lookup.qual]`):
//! - A retained opening's `using namespace` written strictly after a dependent
//!   use in a selected opening does not affect that earlier use, while one
//!   written before it still refuses with `DependentName`.
//! - A moved opening's `using namespace` written strictly after a non-moved
//!   dependent qualified use `legacy::detail::f(x)` does not affect that
//!   earlier use, while one written before it still refuses with
//!   `QualifierUnstable`.

use std::process::Command;

use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_namespace_declarator_in_place,
    respell_out_of_line_in_place,
};

use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

fn run_clang_exit(sources: &Sources, compat: &str, name: &str, program: &str) -> Option<i32> {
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

fn assert_clang_ok(sources: &Sources, compat: &str, name: &str, program: &str) {
    if let Some(rc) = run_clang_exit(sources, compat, name, program) {
        assert_eq!(rc, 0, "{name} c{compat}");
    }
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
    let pos = source.find(declarator).unwrap_or_else(|| panic!("missing {declarator}"));
    let offset = pos + tail_offset;
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing Redecl row for {declarator}"))
}

/// `[namespace.udir]/2`: a retained opening's `using namespace b;` written
/// after a selected opening's template `g(T x)` does not affect `g(T x)`
/// (certifies), whereas one written before `g(T x)` does affect `g(T x)`
/// (refuses with `DependentName`).
#[test]
fn wp4984_retained_udir_after_selected_dependent_use_certifies_and_before_refuses() {
    let after_src = "\
namespace a { int f(long) { return 1; } }
namespace b { int f(int) { return 2; } }
using namespace a;
namespace legacy::detail {
  template <class T> int g(T x) { return f(x); }
  int anchor();
}
namespace legacy::detail {
  using namespace b;
  int keep() { return f(1); }
}
int legacy::detail::anchor() { return g(1); }
";
    let before_src = "\
namespace a { int f(long) { return 1; } }
namespace b { int f(int) { return 2; } }
using namespace a;
namespace legacy::detail {
  using namespace b;
  int keep() { return f(1); }
}
namespace legacy::detail {
  template <class T> int g(T x) { return f(x); }
  int anchor();
}
int legacy::detail::anchor() { return g(1); }
";
    for (is_after, tag, src, chosen_idx, orig_anchor) in
        [(true, "after", after_src, 0, 1), (false, "before", before_src, 1, 2)]
    {
        let edited = src
            .replacen(
                "namespace legacy::detail {\n  template <class T> int g",
                "namespace acme::detail {\n  template <class T> int g",
                1,
            )
            .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1);
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            assert_clang_ok(
                &sources,
                compat,
                &format!("ret-udir-{tag}-orig"),
                &format!(
                    "{src}int main() {{ return (legacy::detail::anchor() == {orig_anchor} && legacy::detail::keep() == 2) ? 0 : 1; }}\n"
                ),
            );
            assert_clang_ok(
                &sources,
                compat,
                &format!("ret-udir-{tag}-edit"),
                &format!(
                    "{edited}int main() {{ return (acme::detail::anchor() == 1 && legacy::detail::keep() == 2) ? 0 : 1; }}\n"
                ),
            );
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen = opening_nth(fe, "detail", chosen_idx);
                let acme = ast.symbols().intern("acme");
                let detail = ast.symbols().intern("detail");
                let anchor = redecl_row(fe, src, "legacy::detail::anchor");
                if is_after {
                    assert_eq!(
                        respell_out_of_line_in_place(&session, anchor, &[chosen], acme),
                        Ok(vec![acme, detail]),
                        "later retained udir must certify c{compat}"
                    );
                    for form in FORMS {
                        assert!(
                            respell_namespace_declarator_in_place(
                                &session,
                                anchor,
                                &[chosen],
                                acme,
                                form
                            )
                            .is_ok(),
                            "later retained udir {form:?} c{compat}"
                        );
                    }
                } else {
                    assert_eq!(
                        respell_out_of_line_in_place(&session, anchor, &[chosen], acme),
                        Err(RequalReason::DependentName),
                        "earlier retained udir must refuse c{compat}"
                    );
                }
            });
        }
    }
}

/// `[namespace.udir]/2` + `[basic.lookup.qual]`: a non-moved dependent
/// qualified call `legacy::detail::f(x)` written before a moved opening's
/// `using namespace b;` cannot observe the later directive (certifies), whereas
/// one written after the moved opening's `using namespace b;` can observe it
/// (refuses with `QualifierUnstable`).
#[test]
fn wp4984_moved_udir_after_non_moved_dep_qual_certifies_and_before_refuses() {
    let early_qual_src = "\
namespace a { int f(long) { return 1; } }
namespace b { int f(int) { return 2; } }
namespace legacy::detail {
  using namespace a;
}
template <class T> int qual_call(T x) { return legacy::detail::f(x); }
namespace legacy::detail {
  using namespace b;
  int anchor();
}
int legacy::detail::anchor() { return f(1); }
";
    let late_qual_src = "\
namespace a { int f(long) { return 1; } }
namespace b { int f(int) { return 2; } }
namespace legacy::detail {
  using namespace a;
}
namespace legacy::detail {
  using namespace b;
  int anchor();
}
template <class T> int qual_call(T x) { return legacy::detail::f(x); }
int legacy::detail::anchor() { return f(1); }
";
    for (is_early, tag, src, orig_qual) in
        [(true, "early", early_qual_src, 1), (false, "late", late_qual_src, 2)]
    {
        let edited = src
            .replacen(
                "namespace legacy::detail {\n  using namespace b;",
                "namespace acme::detail {\n  using namespace b;",
                1,
            )
            .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1);
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            assert_clang_ok(
                &sources,
                compat,
                &format!("dep-qual-{tag}-orig"),
                &format!(
                    "{src}int main() {{ return (qual_call(1) == {orig_qual} && legacy::detail::anchor() == 2) ? 0 : 1; }}\n"
                ),
            );
            assert_clang_ok(
                &sources,
                compat,
                &format!("dep-qual-{tag}-edit"),
                &format!(
                    "{edited}int main() {{ return (qual_call(1) == 1 && acme::detail::anchor() == 2) ? 0 : 1; }}\n"
                ),
            );
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen = opening_nth(fe, "detail", 1);
                let acme = ast.symbols().intern("acme");
                let detail = ast.symbols().intern("detail");
                let anchor = redecl_row(fe, src, "legacy::detail::anchor");
                let expected = if is_early {
                    Ok(vec![acme, detail])
                } else {
                    Err(RequalReason::QualifierUnstable)
                };
                assert_eq!(
                    respell_out_of_line_in_place(&session, anchor, &[chosen], acme),
                    expected,
                    "{tag} dep qual c{compat}"
                );
            });
        }
    }
}
