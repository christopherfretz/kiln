//! WP-4800: moved-only entities' out-of-line definitions may use names brought
//! into the moved namespace by a `using`-declaration, `using enum`, or
//! `using`-directive in a moved opening (`[namespace.memdef]/2`,
//! `[namespace.udecl]`, `[namespace.udir]`, `[namespace.def]/8`), while
//! split/retained entities, explicit `old_root`-qualified uses, and inline
//! namespaces whose `inline` keyword is dropped in `new_root` continue to
//! refuse with `QualifierUnstable`.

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

struct PositiveOracleCase {
    label: &'static str,
    source: &'static str,
    anchor: &'static str,
    sel_indices: &'static [usize],
    edit_reps: &'static [(&'static str, &'static str)],
    main_orig: &'static str,
    main_edit: &'static str,
}

const POSITIVE_ORACLE_CASES: &[PositiveOracleCase] = &[
    PositiveOracleCase {
        label: "repro-using-decl-ool-fn",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::helper;",
                "namespace acme::detail { using other_ns::helper;",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-decl-ool-fn-with-param-and-local",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(long x); }
int legacy::detail::anchor(long x) { int v = helper(x); return v; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::helper;",
                "namespace acme::detail { using other_ns::helper;",
            ),
            ("int legacy::detail::anchor(long x)", "int ::acme::detail::anchor(long x)"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(42L); }\n",
        main_edit: "int main() { return acme::detail::anchor(42L); }\n",
    },
    PositiveOracleCase {
        label: "using-decl-ool-fn-lambda",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { auto f = [] { return helper(42L); }; return f(); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::helper;",
                "namespace acme::detail { using other_ns::helper;",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-directive-ool-fn",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using namespace other_ns; int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using namespace other_ns;",
                "namespace acme::detail { using namespace other_ns;",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-enum-ool-fn",
        source: "\
namespace other_ns { enum class E { A = 0 }; }
constexpr int A = 1;
namespace legacy::detail { int keep(); }
namespace legacy::detail { using enum other_ns::E; int anchor(); }
int legacy::detail::anchor() { return static_cast<int>(A); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using enum other_ns::E;",
                "namespace acme::detail { using enum other_ns::E;",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-decl-ool-nested-class-method",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; struct C { struct Inner; }; int anchor(); }
struct legacy::detail::C::Inner { int m() { return helper(42L); } };
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::helper;",
                "namespace acme::detail { using other_ns::helper;",
            ),
            ("struct legacy::detail::C::Inner", "struct ::acme::detail::C::Inner"),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::C::Inner{}.m() + legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::C::Inner{}.m() + acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-decl-ool-fn-template-spec",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  namespace sub { using other_ns::helper; template<class T> int tf(T x); }
  int anchor();
}
template<class T> int legacy::detail::sub::tf(T x) { return helper(x); }
int legacy::detail::anchor() { return sub::tf(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail {\n  namespace sub { using other_ns::helper;",
                "namespace acme::detail {\n  namespace sub { using other_ns::helper;",
            ),
            ("int legacy::detail::sub::tf(T x)", "int ::acme::detail::sub::tf(T x)"),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "using-decl-inline-ns-with-inline-kw-preserved",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { inline namespace v1 { using other_ns::helper; } int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { inline namespace v1",
                "namespace acme::detail { inline namespace v1",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "two-moved-openings-using-and-anchor",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1, 2],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::helper;",
                "namespace acme::detail { using other_ns::helper;",
            ),
            ("namespace legacy::detail { int anchor();", "namespace acme::detail { int anchor();"),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
    PositiveOracleCase {
        label: "token-less-range-for-deref-via-moved-using",
        source: "\
struct Iter { int *p; };
bool operator!=(Iter a, Iter b) { return a.p != b.p; }
Iter &operator++(Iter &it) { ++it.p; return it; }
int operator*(const Iter &it) { return *it.p; }
namespace other_ns {
  int operator*(Iter &) { return 0; }
}
struct Range {
  int data[1];
  Iter begin() { return Iter{data}; }
  Iter end() { return Iter{data + 1}; }
};
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::operator*; int anchor(); }
int legacy::detail::anchor() {
  Range r{{1}};
  int sum = 0;
  for (int v : r) sum += v;
  return sum;
}
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        edit_reps: &[
            (
                "namespace legacy::detail { using other_ns::operator*;",
                "namespace acme::detail { using other_ns::operator*;",
            ),
            ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
        ],
        main_orig: "int main() { return legacy::detail::anchor(); }\n",
        main_edit: "int main() { return acme::detail::anchor(); }\n",
    },
];

/// WP-4800 (`[namespace.memdef]/2`, `[namespace.udecl]`, `[namespace.udir]`):
/// moved-only entities' out-of-line bodies (free functions, params/locals,
/// lambdas, nested class methods, function templates, range-for token-less
/// lookups, preserved `inline namespace`, and multi-opening selections) using
/// names from a `using`-decl, `using enum`, or `using`-directive in the moved
/// opening certify at both compat 19 and 22, and clang 19/22 confirm identical
/// runtime behavior (`orig=0`, `edited=0`).
#[test]
fn wp4800_moved_only_out_of_line_bodies_using_moved_using_certify_and_match_clang() {
    for case in POSITIVE_ORACLE_CASES {
        let mut edited = case.source.to_owned();
        for &(from, to) in case.edit_reps {
            edited = edited.replacen(from, to, 1);
        }
        let orig_prog = format!("{}{}", case.source, case.main_orig);
        let edit_prog = format!("{edited}{}", case.main_edit);
        let sources = Sources::new("", case.source);
        for compat in ["19", "22"] {
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{}-orig", case.label), &orig_prog)
            {
                assert_eq!(rc, 0, "{} c{compat}: original must exit 0", case.label);
            }
            if let Some(rc) =
                run_clang_exit_code(&sources, compat, &format!("{}-edit", case.label), &edit_prog)
            {
                assert_eq!(rc, 0, "{} c{compat}: edited program must still exit 0", case.label);
            }
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen: Vec<DeclId> =
                    case.sel_indices.iter().map(|&idx| opening_nth(fe, "detail", idx)).collect();
                let acme = ast.symbols().intern("acme");
                let detail = ast.symbols().intern("detail");
                let terminal = redecl_row(fe, case.source, case.anchor);
                assert_eq!(
                    respell_out_of_line_in_place(&session, terminal, &chosen, acme),
                    Ok(vec![acme, detail]),
                    "{} c{compat} out_of_line",
                    case.label
                );
                for form in FORMS {
                    assert!(
                        respell_namespace_declarator_in_place(
                            &session, terminal, &chosen, acme, form
                        )
                        .is_ok(),
                        "{} c{compat} {form:?}",
                        case.label
                    );
                }
            });
        }
    }
}

/// WP-4800 (`[namespace.memdef]/2`): out-of-line member function and static
/// data member definitions of moved-only classes using names from a `using` or
/// `using namespace` in the moved opening certify through
/// `respell_member_declarator_in_place` (all forms) as well as
/// `respell_out_of_line_in_place`, and run identically under clang 19 and 22.
#[test]
fn wp4800_moved_only_class_member_and_static_data_definitions_certify_and_run() {
    let source = "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail {
  using other_ns::helper;
  struct C {
    int m();
    static int s;
  };
  int anchor();
}
int legacy::detail::C::m() { return helper(42L); }
int legacy::detail::C::s = helper(42L);
int legacy::detail::anchor() { return 0; }
";
    let edited = source
        .replacen(
            "namespace legacy::detail {\n  using other_ns::helper;",
            "namespace acme::detail {\n  using other_ns::helper;",
            1,
        )
        .replacen("int legacy::detail::C::m()", "int ::acme::detail::C::m()", 1)
        .replacen("int legacy::detail::C::s =", "int ::acme::detail::C::s =", 1)
        .replacen("int legacy::detail::anchor()", "int ::acme::detail::anchor()", 1);
    let orig_prog = format!(
        "{source}int main() {{ return legacy::detail::C{{}}.m() + legacy::detail::C::s + legacy::detail::anchor(); }}\n"
    );
    let edit_prog = format!(
        "{edited}int main() {{ return acme::detail::C{{}}.m() + acme::detail::C::s + acme::detail::anchor(); }}\n"
    );

    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        if let Some(rc) = run_clang_exit_code(&sources, compat, "member-orig", &orig_prog) {
            assert_eq!(rc, 0, "member c{compat}: orig must exit 0");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, "member-edit", &edit_prog) {
            assert_eq!(rc, 0, "member c{compat}: edit must still exit 0");
        }
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let anchor = redecl_row(fe, source, "legacy::detail::anchor");
            assert_eq!(
                respell_out_of_line_in_place(&session, anchor, &[chosen], acme),
                Ok(vec![acme, detail]),
                "member anchor c{compat}"
            );
            let member_cases: &[(&str, &[MemberDeclaratorForm])] = &[
                ("legacy::detail::C::m", &FORMS),
                ("legacy::detail::C::s", &[Unrooted, ParenthesizedRooted]),
            ];
            for &(member_decl, forms) in member_cases {
                let terminal = redecl_row(fe, source, member_decl);
                for &form in forms {
                    assert!(
                        respell_member_declarator_in_place(
                            &session,
                            terminal,
                            &[chosen],
                            acme,
                            form
                        )
                        .is_ok(),
                        "{member_decl} c{compat} {form:?}"
                    );
                }
            }
        });
    }
}

/// WP-4800 (`[namespace.memdef]/2`, `[namespace.udir]`): namespace-scope
/// `using namespace moved_sub;` in a moved opening combined with an out-of-line
/// `int legacy::detail::use_all()` containing local `Moved m`, unqualified
/// `s()`, `extern "C" shared_c_helper`, explicit `legacy::detail::stayed_only()`,
/// and `main()` calling `legacy::detail::use_all()` certifies at compat 19 & 22
/// and runs identically under clang 19 & 22.
#[test]
fn wp4800_moved_ns_scope_using_directive_with_ool_use_all_and_qualified_retained_certifies() {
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
  using namespace moved_sub;
  template<class T> int id_tmpl(T x) { return outer_fn(x); }
  int use_all();
  int anchor();
}
int legacy::detail::use_all() {
  Moved m{sel_helper(10)};
  return m.n + s() + shared_c_helper(10) + id_tmpl(9) + legacy::detail::stayed_only() - 10;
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
        if let Some(rc) = run_clang_exit_code(&sources, compat, "use-all-orig", source) {
            assert_eq!(rc, 0, "use-all c{compat}: orig must exit 0");
        }
        if let Some(rc) = run_clang_exit_code(&sources, compat, "use-all-edit", &edited) {
            assert_eq!(rc, 0, "use-all c{compat}: edit must still exit 0");
        }
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let chosen = opening_nth(fe, "detail", 1);
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            for decl in ["legacy::detail::use_all", "legacy::detail::anchor"] {
                let terminal = redecl_row(fe, source, decl);
                assert_eq!(
                    respell_out_of_line_in_place(&session, terminal, &[chosen], acme),
                    Ok(vec![acme, detail]),
                    "use-all {decl} c{compat} out_of_line"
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
                        "use-all {decl} c{compat} {form:?}"
                    );
                }
            }
        });
    }
}

struct NegativeOracle {
    edit_reps: &'static [(&'static str, &'static str)],
    main_orig: &'static str,
    main_edit: &'static str,
}

const STD_CXX20: &[&str] = &["-std=c++20"];
const STD_CXX26_REFL: &[&str] = &["-std=c++26", "-freflection"];

struct NegativeRefusalCase {
    label: &'static str,
    source: &'static str,
    anchor: &'static str,
    sel_indices: &'static [usize],
    oracle: Option<NegativeOracle>,
    std_args: &'static [&'static str],
}

const NEGATIVE_SOUNDNESS_CASES: &[NegativeRefusalCase] = &[
    NegativeRefusalCase {
        label: "split-entity-redeclared-in-both-sides",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int f(); }
namespace legacy::detail { using other_ns::helper; int f(); int anchor(); }
int legacy::detail::f() { return helper(42L); }
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "extern-c-entity-redeclared-in-both-sides",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { extern \"C\" int cf(); }
namespace legacy::detail { using other_ns::helper; extern \"C\" int cf(); int anchor(); }
int legacy::detail::cf() { return helper(42L); }
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::cf(); }\n",
            main_edit: "int main() { return legacy::detail::cf(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "member-of-split-class-forward-declared-in-retained",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { struct C; }
namespace legacy::detail { using other_ns::helper; struct C { int m(); }; int anchor(); }
int legacy::detail::C::m() { return helper(42L); }
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "explicit-old-root-qualified-use-in-moved-ool-body",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return legacy::detail::helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "rooted-old-root-qualified-use-in-moved-ool-body",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return ::legacy::detail::helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "old-root-param-type-using-moved-using-type",
        source: "\
namespace other_ns { struct T { char c[4]; }; }
namespace fallback { struct T { char c[1]; }; }
namespace legacy::detail { using namespace fallback; }
namespace legacy::detail { using other_ns::T; int anchor(const T *); }
int legacy::detail::anchor(const legacy::detail::T *) { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "non-moved-namespace-alias-in-moved-ool-body",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
namespace ld = legacy::detail;
int legacy::detail::anchor() { return ld::helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "old-root-body-type-using-moved-using-type",
        source: "\
namespace other_ns { struct T { char c[4]; }; }
namespace fallback { struct T { char c[1]; }; }
namespace legacy::detail { using namespace fallback; }
namespace legacy::detail { using other_ns::T; int anchor(); }
int legacy::detail::anchor() { return sizeof(legacy::detail::T) == 4 ? 0 : 1; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::T;",
                    "namespace acme::detail { using other_ns::T;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "retained-opening-after-moved-using-still-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
namespace legacy::detail { int g() { return helper(42L); } }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::g(); }\n",
            main_edit: "int main() { return legacy::detail::g(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "broken-inline-ns-non-inline-reopen-ool-body",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { inline namespace v1 { int keep_v1(); } }
namespace legacy::detail::v1 { using other_ns::helper; }
namespace legacy::detail { int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1, 2],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail::v1 { using other_ns::helper;",
                    "namespace acme::detail::v1 { using other_ns::helper;",
                ),
                (
                    "namespace legacy::detail { int anchor();",
                    "namespace acme::detail { int anchor();",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "broken-inline-ns-non-inline-reopen-inline-body",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { inline namespace v1 { int keep_v1(); } }
namespace legacy::detail::v1 { using other_ns::helper; }
namespace legacy::detail { int use() { return helper(42L); } int anchor(); }
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1, 2],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail::v1 { using other_ns::helper;",
                    "namespace acme::detail::v1 { using other_ns::helper;",
                ),
                ("namespace legacy::detail { int use()", "namespace acme::detail { int use()"),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::use(); }\n",
            main_edit: "int main() { return acme::detail::use(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "dependent-old-root-qualified-call-still-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
template<class T> int dep_use(T x) { return legacy::detail::helper(x); }
int legacy::detail::anchor() { return 0; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail { using other_ns::helper;",
                    "namespace acme::detail { using other_ns::helper;",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return dep_use(42L); }\n",
            main_edit: "int main() { return dep_use(42L); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "explicit-old-root-qualified-using-directive-call-in-ool-body",
        source: "\
namespace fallback { int s(int) { return 1; } }
namespace legacy::detail { using namespace fallback; }
namespace legacy::detail {
  namespace moved_sub { int s(long) { return 0; } }
  using namespace moved_sub;
  int anchor();
}
int legacy::detail::anchor() { return legacy::detail::s(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: Some(NegativeOracle {
            edit_reps: &[
                (
                    "namespace legacy::detail {\n  namespace moved_sub",
                    "namespace acme::detail {\n  namespace moved_sub",
                ),
                ("int legacy::detail::anchor()", "int ::acme::detail::anchor()"),
            ],
            main_orig: "int main() { return legacy::detail::anchor(); }\n",
            main_edit: "int main() { return acme::detail::anchor(); }\n",
        }),
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "route-not-in-scope-qualified-member-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { struct S { static constexpr int k = 0; }; }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
int use_it() { return legacy::detail::S::k; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX20,
    },
    NegativeRefusalCase {
        label: "route-incomplete-using-if-exists-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
using legacy::detail::not_here __attribute__((using_if_exists));
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX20,
    },
    // The C++26 reflection rows refuse because their reflection operand
    // (`^^legacy::detail::sub` / `^^legacy::detail::anchor`) leaves the
    // `detail` `RefRole::Nns` row unconsumed.
    NegativeRefusalCase {
        label: "unconsumed-nns-reflection-splice-scope-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { namespace sub { int x = 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
int use_splice() { return [: ^^legacy::detail::sub :]::x; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX26_REFL,
    },
    // `[: ^^legacy::detail :]::x` certified before WP-5560 only because the
    // operand `detail` had no row: the checker never saw that the unmoved
    // code reads the split namespace. Its row is an unconsumed
    // `RefRole::Nns` row now. (`x` stays, so this one edit is harmless; the
    // twin below, with the moved name in place of `x`, is not, and no row
    // of the splice says which of the two is written.)
    NegativeRefusalCase {
        label: "reflected-split-namespace-splice-scope-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int x = 1; }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
int use_splice() { return [: ^^legacy::detail :]::x; }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX26_REFL,
    },
    NegativeRefusalCase {
        label: "reflected-split-namespace-splices-the-moved-using",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
int use_splice() { return [: ^^legacy::detail :]::helper(42L); }
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX26_REFL,
    },
    // A bare template name (`^^legacy::detail::C`) keeps the refusal it had
    // without a row; `^^legacy::detail::C<int>` is a type-id.
    NegativeRefusalCase {
        label: "unconsumed-nns-reflected-template-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { template<class T> struct C {}; }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
constexpr auto r = ^^legacy::detail::C;
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX26_REFL,
    },
    NegativeRefusalCase {
        label: "unconsumed-nns-reflection-operand-old-root-refuses",
        source: "\
namespace other_ns { int helper(long) { return 0; } }
namespace legacy::detail { int helper(int) { return 1; } }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return 0; }
constexpr auto r = ^^legacy::detail::anchor;
",
        anchor: "legacy::detail::anchor",
        sel_indices: &[1],
        oracle: None,
        std_args: STD_CXX26_REFL,
    },
];

/// WP-4800 soundness controls (`[namespace.memdef]/2`, `[namespace.def]/8`,
/// `[basic.lookup.qual]`): entities that are NOT moved-only (redeclared on both
/// sides, `extern "C"` on both sides, or members of a split class), explicit
/// `legacy::detail::` / `::legacy::detail::` qualified uses inside moved-only
/// out-of-line bodies, retained openings after the moved `using`, and inline
/// namespaces whose first moved opening omits `inline` must all continue to
/// refuse with `QualifierUnstable` (clang 19 & 22 confirm `orig=0 -> edit=1`).
#[test]
fn wp4800_non_moved_only_explicit_old_root_and_broken_inline_still_refuse() {
    for case in NEGATIVE_SOUNDNESS_CASES {
        let sources = Sources::new("", case.source);
        let oracle_progs = case.oracle.as_ref().map(|o| {
            let mut edited = case.source.to_owned();
            for &(from, to) in o.edit_reps {
                edited = edited.replacen(from, to, 1);
            }
            (format!("{}{}", case.source, o.main_orig), format!("{edited}{}", o.main_edit))
        });
        for compat in ["19", "22"] {
            if let Some((ref orig_prog, ref edit_prog)) = oracle_progs {
                if let Some(rc) = run_clang_exit_code(
                    &sources,
                    compat,
                    &format!("{}-orig", case.label),
                    orig_prog,
                ) {
                    assert_eq!(rc, 0, "{} c{compat}: orig must exit 0", case.label);
                }
                if let Some(rc) = run_clang_exit_code(
                    &sources,
                    compat,
                    &format!("{}-edit", case.label),
                    edit_prog,
                ) {
                    assert_ne!(
                        rc, 0,
                        "{} c{compat}: naive edit silently changed runtime",
                        case.label
                    );
                }
            }
            sources.check_with_args(compat, case.std_args, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen: Vec<DeclId> =
                    case.sel_indices.iter().map(|&idx| opening_nth(fe, "detail", idx)).collect();
                let acme = ast.symbols().intern("acme");
                let terminal = redecl_row(fe, case.source, case.anchor);
                assert_eq!(
                    respell_out_of_line_in_place(&session, terminal, &chosen, acme),
                    Err(RequalReason::QualifierUnstable),
                    "{} c{compat} out_of_line",
                    case.label
                );
                for form in FORMS {
                    assert_eq!(
                        respell_namespace_declarator_in_place(
                            &session, terminal, &chosen, acme, form
                        ),
                        Err(RequalReason::QualifierUnstable),
                        "{} c{compat} {form:?}",
                        case.label
                    );
                }
            });
        }
    }
}

/// The twins of the reflection refusals above whose operand is a type-id:
/// they had an entry before WP-5560, and its mark changes no answer.
#[test]
fn wp5560_reflected_types_of_a_split_namespace_still_certify() {
    for operand in ["S", "C<int>", "C<5>"] {
        let param = if operand == "C<5>" { "int" } else { "class" };
        let source = format!(
            "\
namespace other_ns {{ int helper(long) {{ return 0; }} }}
namespace legacy::detail {{ struct S {{}}; template<{param} T> struct C {{}}; }}
namespace legacy::detail {{ using other_ns::helper; int anchor(); }}
int legacy::detail::anchor() {{ return 0; }}
constexpr auto r = ^^legacy::detail::{operand};
"
        );
        let sources = Sources::new("", &source);
        for compat in ["19", "22"] {
            sources.check_with_args(compat, STD_CXX26_REFL, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
                let chosen = [opening_nth(fe, "detail", 1)];
                let acme = ast.symbols().intern("acme");
                let terminal = redecl_row(fe, &source, "legacy::detail::anchor");
                let answer = respell_out_of_line_in_place(&session, terminal, &chosen, acme);
                assert!(answer.is_ok(), "{operand} c{compat}: {answer:?}");
            });
        }
    }
}
