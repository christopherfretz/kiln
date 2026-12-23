//! WP-5589: `TemplateTables::var_def_insts` and `-fkiln-dump-var-def-insts`
//! (spec/ast.md §8.11, spec/sema-templates.md §4.6).
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::templates::VarDefInst;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

fn dump_at(name: &str, src: &str, compat: &str, extra: &[&str], expect_ok: bool) -> String {
    let d = scratch::scratch(&format!("vdi_{name}_c{compat}"));
    let path = d.join("t.cpp");
    std::fs::write(&path, src).unwrap();
    let compat_flag = format!("-fclang-compat={compat}");
    let mut args = vec![
        "--target=x86_64-unknown-linux-gnu",
        "-std=c++23",
        compat_flag.as_str(),
        "-fsyntax-only",
        "-fkiln-dump-var-def-insts",
        "-w",
    ];
    args.extend_from_slice(extra);
    args.push("t.cpp");
    let o = run_kiln(&d, &args);
    if expect_ok {
        assert_eq!(o.code, 0, "kiln++ {args:?} failed:\n{}", o.stderr);
    }
    o.stdout
}

fn assert_dump_both(name: &str, src: &str, extra: &[&str], expected: &str) {
    let c19 = dump_at(name, src, "19", extra, true);
    let c22 = dump_at(name, src, "22", extra, true);
    assert_eq!(c19, expected, "{name} (compat 19)");
    assert_eq!(c22, expected, "{name} (compat 22)");
}

fn assert_dump_both_err(name: &str, src: &str, extra: &[&str], expected: &str) {
    let c19 = dump_at(name, src, "19", extra, false);
    let c22 = dump_at(name, src, "22", extra, false);
    assert_eq!(c19, expected, "{name} (compat 19)");
    assert_eq!(c22, expected, "{name} (compat 22)");
}

#[test]
fn depth_one_and_two_instantiations() {
    let src = r#"
int next();
template<class T> struct X { static const int m; };
template<class T> const int X<T>::m = next();
template<class T> struct W { enum { e = sizeof(X<T>::m) }; static inline int k = X<T>::m; };
template<class T> struct W2 { enum { e = W<T>::e }; static inline int k = W<T>::k; };
int a = W<int>::k;
int b = W2<double>::k;
"#;
    assert_dump_both(
        "depth12",
        src,
        &[],
        "W2<double>::k flags=TRIVIAL_DTOR\n\
         W<double>::k flags=TRIVIAL_DTOR\n\
         W<int>::k flags=TRIVIAL_DTOR\n\
         X<double>::m flags=TRIVIAL_DTOR\n\
         X<int>::m flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn var_templates_partial_auto_member_and_cwg727() {
    let src = r#"
int next();
template<class T> int vt = next();
template<class T> int vt<T*> = next() + 1;
template<class T> const auto av = next();
template<class T> struct Box {
    template<class U> static inline T mv = T(next());
    template<> static inline T mv<char> = T(next() + 2);
};
int a = vt<int> + vt<int*> + av<long> + Box<int>::mv<double> + Box<int>::mv<char>;
"#;
    assert_dump_both(
        "var_templates",
        src,
        &[],
        "Box<int>::mv<char> flags=TRIVIAL_DTOR\n\
         Box<int>::mv<double> flags=TRIVIAL_DTOR\n\
         av<long> flags=TRIVIAL_DTOR\n\
         vt<int *> flags=TRIVIAL_DTOR\n\
         vt<int> flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn dropped_candidate_array_bound_default_arg_nsdmi_noexcept_concept() {
    let src = r#"
int next();
template<class T> constexpr int kBound = sizeof(T);
template<class T> int vCand = next();
template<class T> constexpr bool kNoex = sizeof(T) > 0;
template<class T> constexpr bool kReq = sizeof(T) > 0;
template<class T> concept C = kReq<T>;

template<class T> auto pick(T, int = vCand<T>) -> typename T::nope;
int pick(int);

template<class T> struct Holder {
    static inline int m = next();
    int f = m;
    int g(int x = m) noexcept(kNoex<T>) { return x; }
};

int arr[kBound<long>];
int r1 = pick(0);
static_assert(C<int>);
int run() {
    Holder<int> h;
    return h.f + h.g();
}
"#;
    assert_dump_both(
        "misc_routes",
        src,
        &[],
        "Holder<int>::m flags=TRIVIAL_DTOR\n\
         kBound<long> flags=CONST_DECLARED,TRIVIAL_DTOR\n\
         kNoex<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n\
         kReq<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n",
    );
}

#[test]
fn dropped_candidate_that_instantiates_var() {
    let src = r#"
template<class T> constexpr int bad_v = sizeof(T) + 1;
template<int N> struct Tag {};
template<class T> int f(T, Tag<bad_v<T>>, typename T::missing*);
int f(int, Tag<5>, void*);
int x = f(0, Tag<5>{}, nullptr);
"#;
    assert_dump_both(
        "dropped_cand",
        src,
        &[],
        "bad_v<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n",
    );
}

#[test]
fn nested_local_lambda_and_member_defined_with_class() {
    let src = r#"
int next();
template<class T> struct X { static const int m; };
template<class T> const int X<T>::m = next();
template<class T> struct Arr { static const int a[]; };
template<class T> const int Arr<T>::a[] = { next(), 2 };

template<class T> struct Outer {
    static inline auto deduced = next();
    static inline int arr[] = { next(), 2 };
    struct Inner {
        static inline int im = next();
        struct Deep {
            static inline int dm = next();
        };
    };
};

inline int lam_ns = []() { return X<char>::m; }();
template<class T> int fn_local() {
    struct Local {
        int g() { return X<T>::m; }
    };
    auto lam = []() {
        struct InLam {
            int h() { return X<long>::m; }
        };
        return InLam().h();
    };
    return Local().g() + lam();
}

int sz = sizeof(Arr<int>::a);
int r = Outer<int>::deduced
      + Outer<int>::arr[0]
      + Outer<int>::Inner::im
      + Outer<int>::Inner::Deep::dm
      + lam_ns
      + fn_local<short>();
"#;
    assert_dump_both(
        "nested_local_lambda",
        src,
        &[],
        "Arr<int>::a flags=TRIVIAL_DTOR\n\
         Outer<int>::Inner::Deep::dm flags=TRIVIAL_DTOR\n\
         Outer<int>::Inner::im flags=TRIVIAL_DTOR\n\
         Outer<int>::arr flags=TRIVIAL_DTOR\n\
         Outer<int>::deduced flags=TRIVIAL_DTOR\n\
         X<char>::m flags=TRIVIAL_DTOR\n\
         X<long>::m flags=TRIVIAL_DTOR\n\
         X<short>::m flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn end_of_tu_drain_and_chained_bodies_and_thread_local() {
    let src = r#"
int next();
template<class T> struct X { static inline int m = next(); };
template<class T> thread_local int tl = next();
template<class T> int step2() { return X<T>::m + tl<T>; }
template<class T> int step1() { return step2<T>(); }
int main() { return step1<int>(); }
"#;
    assert_dump_both(
        "drain_chain_tl",
        src,
        &[],
        "X<int>::m flags=TRIVIAL_DTOR\n\
         tl<int> flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn recursion_and_failed_substitution_keeps_entry() {
    let src_rec = r#"
template<int N> int rec = rec<N - 1> + 1;
template<> int rec<0> = 1;
int r = rec<2>;
"#;
    assert_dump_both(
        "recursion",
        src_rec,
        &[],
        "rec<1> flags=TRIVIAL_DTOR\n\
         rec<2> flags=TRIVIAL_DTOR\n",
    );

    let src_fail = r#"
template<class T> int broken = T::no_such_member;
int r = broken<int>;
"#;
    assert_dump_both_err(
        "failed_subst",
        src_fail,
        &[],
        "broken<int> flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn flags_explicit_extern_decl_and_undefined() {
    let src_expl = r#"
int next();
template<class T> int v = next();
template<class T> struct S { static int m; };
template<class T> int S<T>::m = next();
template<class T> struct Early { static inline int k = next(); };

int use_early = Early<int>::k;
template struct Early<int>;
template int v<int>;
template int S<int>::m;
template struct S<double>;
"#;
    assert_dump_both(
        "explicit_flags",
        src_expl,
        &[],
        "Early<int>::k flags=EXPLICIT,TRIVIAL_DTOR\n\
         S<double>::m flags=EXPLICIT,TRIVIAL_DTOR\n\
         S<int>::m flags=EXPLICIT,TRIVIAL_DTOR\n\
         v<int> flags=EXPLICIT,TRIVIAL_DTOR\n",
    );

    // `extern template` alone creates NO entry; `extern template` with a need
    // creates an entry with EXTERN_DECL; `extern template` after an earlier
    // requirement marks EXTERN_DECL on the existing entry.
    let src_ext = r#"
int next();
template<class T> int alone = next();
extern template int alone<int>;

template<class T> int needed = next();
extern template int needed<int>;
int use_needed = needed<int>;

template<class T> int late_ext = next();
int use_late = late_ext<int>;
extern template int late_ext<int>;

template<class T> struct C { static inline int m = next(); };
extern template struct C<int>;
int use_c = C<int>::m;
"#;
    assert_dump_both(
        "extern_decl_flags",
        src_ext,
        &[],
        "C<int>::m flags=EXTERN_DECL,TRIVIAL_DTOR\n\
         late_ext<int> flags=EXTERN_DECL,TRIVIAL_DTOR\n\
         needed<int> flags=EXTERN_DECL,TRIVIAL_DTOR\n",
    );

    // Required static member with no out-of-line definition -> UNDEFINED;
    // another whose pattern IS defined later in the same TU has UNDEFINED cleared.
    let src_undef = r#"
template<class T> struct Missing { static int m; };
int* p1 = &Missing<int>::m;

template<class T> struct Later { static int m; };
int* p2 = &Later<int>::m;
template<class T> int Later<T>::m = 7;
"#;
    assert_dump_both(
        "undefined_flag",
        src_undef,
        &[],
        "Later<int>::m flags=TRIVIAL_DTOR\n\
         Missing<int>::m flags=UNDEFINED,TRIVIAL_DTOR\n",
    );
}

#[test]
fn flags_const_declared_and_trivial_dtor_never_completes() {
    // Non-trivial dtor, reference, constinit, constexpr, plain const, array,
    // and incomplete type whose completion would static_assert-fail.
    let src = r#"
int next();
struct Triv { int x; };
struct NonTriv { ~NonTriv(); int x; };
template<class T> struct Boom { static_assert(sizeof(T) == 0, "must not complete"); };

template<class T> constexpr int c_expr = 1;
template<class T> constinit int c_init = 2;
template<class T> const int plain_const = next();
template<class T> Triv triv_arr[3] = {};
template<class T> NonTriv nontriv_v{};
int global_i = 0;
template<class T> int& ref_v = global_i;

template<class T> struct Inc { static Boom<T> m; };
template<class T> Boom<T> Inc<T>::m;
extern template struct Inc<int>;
template<class T> struct IncU { static Boom<T> m; };

int r = c_expr<int> + c_init<int> + plain_const<int> + triv_arr<int>[0].x + nontriv_v<int>.x + ref_v<int>;
Boom<int>& inc_ref = Inc<int>::m;
Boom<int>& inc_u_ref = IncU<int>::m;
"#;
    assert_dump_both(
        "free_flags",
        src,
        &[],
        "Inc<int>::m flags=EXTERN_DECL\n\
         IncU<int>::m flags=UNDEFINED\n\
         c_expr<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n\
         c_init<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n\
         nontriv_v<int>\n\
         plain_const<int> flags=TRIVIAL_DTOR\n\
         ref_v<int>\n\
         triv_arr<int> flags=TRIVIAL_DTOR\n",
    );
}

#[test]
fn controls_empty_set() {
    let cases = [
        ("no_template", "int g = 1; const int c = 2; int main() { return g + c; }\n"),
        (
            "never_instantiated",
            "template<class T> int v = 1; template<class T> struct X { static inline int m = 2; };\n",
        ),
        (
            "explicit_spec_only",
            "template<class T> int v = 1; template<> int v<int> = 2; \
             template<class T> struct X { static int m; }; template<> int X<int>::m = 3; \
             int main() { return v<int> + X<int>::m; }\n",
        ),
        (
            "static_local_only",
            "template<class T> int f() { static int s = 1; return s; } int main() { return f<int>(); }\n",
        ),
        (
            "candidate_no_var",
            "template<class T> int g(T x) { return x; } int main() { return g(1); }\n",
        ),
    ];
    for (name, src) in cases {
        assert_dump_both(name, src, &[], "");
    }

    // Unevaluated `sizeof(X<int>::m)` / `decltype(X<int>::m)` outside a
    // constant-evaluated context instantiates only the declaration, not the definition.
    let uneval = r#"
template<class T> struct X { static int m; };
template<class T> int X<T>::m = 1;
int sz = sizeof(X<int>::m);
using U = decltype(X<int>::m);
"#;
    assert_dump_both("uneval_decl_only", uneval, &[], "");
}

#[test]
fn pch_snapshot_preserves_entries_and_drains_preamble_queue() {
    let hdr = r#"
int next();
template<class T> struct Pre { static inline int m = next(); };
template<class T> struct Queued { static inline int m = next(); };
template<class T> int deferred_fn() { return Queued<T>::m; }
inline int pre_use = Pre<int>::m;
inline int trigger_queue() { return deferred_fn<int>(); }
"#;
    let body = r#"
template<class T> struct Main { static inline int m = next(); };
int main() { return Main<int>::m + trigger_queue(); }
"#;
    let expected = "Main<int>::m flags=TRIVIAL_DTOR\n\
                    Pre<int>::m flags=TRIVIAL_DTOR\n\
                    Queued<int>::m flags=TRIVIAL_DTOR\n";

    for compat in ["19", "22"] {
        let d = scratch::scratch(&format!("vdi_pch_c{compat}"));
        std::fs::write(d.join("h.h"), hdr).unwrap();
        std::fs::write(d.join("t.cpp"), body).unwrap();
        std::fs::write(d.join("textual.cpp"), format!("#include \"h.h\"\n{body}")).unwrap();
        let cflag = format!("-fclang-compat={compat}");

        let pre = run_kiln(
            &d,
            &[
                "--target=x86_64-unknown-linux-gnu",
                "-std=c++23",
                &cflag,
                "-fkiln-pch-snapshot",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(pre.code, 0, "pch build failed:\n{}", pre.stderr);

        let restored = run_kiln(
            &d,
            &[
                "--target=x86_64-unknown-linux-gnu",
                "-std=c++23",
                &cflag,
                "-include-pch",
                "h.pch",
                "-fsyntax-only",
                "-fkiln-dump-var-def-insts",
                "t.cpp",
            ],
        );
        assert_eq!(restored.code, 0, "pch consume failed:\n{}", restored.stderr);

        let textual = run_kiln(
            &d,
            &[
                "--target=x86_64-unknown-linux-gnu",
                "-std=c++23",
                &cflag,
                "-fsyntax-only",
                "-fkiln-dump-var-def-insts",
                "textual.cpp",
            ],
        );
        assert_eq!(textual.code, 0, "textual failed:\n{}", textual.stderr);

        assert_eq!(restored.stdout, expected, "pch restored (compat {compat})");
        assert_eq!(textual.stdout, expected, "textual (compat {compat})");
    }
}

#[test]
fn module_importer_marks_imported_flag() {
    let mod_src = r#"
export module m;
export template<class T> struct Box { static inline int m = 1; };
template struct Box<int>;
"#;
    let user_src = r#"
import m;
int main() { return Box<int>::m + Box<double>::m; }
"#;
    for compat in ["19", "22"] {
        let d = scratch::scratch(&format!("vdi_mod_c{compat}"));
        std::fs::write(d.join("m.cppm"), mod_src).unwrap();
        std::fs::write(d.join("u.cpp"), user_src).unwrap();
        let cflag = format!("-fclang-compat={compat}");

        let bmi = run_kiln(
            &d,
            &[
                "--target=x86_64-unknown-linux-gnu",
                "-std=c++23",
                &cflag,
                "--precompile",
                "m.cppm",
                "-o",
                "m.pcm",
            ],
        );
        assert_eq!(bmi.code, 0, "precompile failed:\n{}", bmi.stderr);

        let imp = run_kiln(
            &d,
            &[
                "--target=x86_64-unknown-linux-gnu",
                "-std=c++23",
                &cflag,
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "-fkiln-dump-var-def-insts",
                "u.cpp",
            ],
        );
        assert_eq!(imp.code, 0, "import failed:\n{}", imp.stderr);
        assert_eq!(
            imp.stdout,
            "Box<double>::m flags=TRIVIAL_DTOR\n\
             Box<int>::m flags=EXPLICIT,IMPORTED,TRIVIAL_DTOR\n",
            "module import (compat {compat})"
        );
    }
}

#[test]
fn library_api_and_static_init_facts_consistency() {
    let cases: [(&str, &str, &[(&str, u8)]); 5] = [
        ("empty", "int a = 1; template<class T> int v = 2;\n", &[]),
        (
            "var_tmpl",
            "int next(); template<class T> int v = next(); int a = v<int>;\n",
            &[("v<int>", VarDefInst::TRIVIAL_DTOR)],
        ),
        (
            "constexpr_and_nontriv",
            "struct NT { ~NT(); }; template<class T> constexpr int c = 3; \
             template<class T> NT nt{}; int r = c<int>; NT* p = &nt<int>;\n",
            &[
                ("c<int>", VarDefInst::CONST_DECLARED | VarDefInst::TRIVIAL_DTOR),
                ("nt<int>", 0),
            ],
        ),
        (
            "explicit_and_extern",
            "int next(); template<class T> struct S { static inline int m = next(); }; \
             int a = S<int>::m; template struct S<int>; \
             extern template struct S<double>; int b = S<double>::m;\n",
            &[
                ("S<double>::m", VarDefInst::EXTERN_DECL | VarDefInst::TRIVIAL_DTOR),
                ("S<int>::m", VarDefInst::EXPLICIT | VarDefInst::TRIVIAL_DTOR),
            ],
        ),
        (
            "drained_chain",
            "int next(); template<class T> struct X { static inline int m = next(); }; \
             template<class T> int f() { return X<T>::m; } int main() { return f<long>(); }\n",
            &[("X<long>::m", VarDefInst::TRIVIAL_DTOR)],
        ),
    ];

    for (name, src, expected) in cases {
        let d = scratch::scratch(&format!("vdi_api_{name}"));
        let file = d.join("t.cpp");
        std::fs::write(&file, src).unwrap();
        let cl = vec![
            "--target=x86_64-unknown-linux-gnu".to_owned(),
            "-std=c++23".to_owned(),
            "-fsyntax-only".to_owned(),
            "-w".to_owned(),
            file.to_str().unwrap().to_owned(),
        ];

        // First parse: ordinary parse (default FrontEndOptions).
        let r1 = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
            let list = fe.ast.templates.var_def_insts();
            let mut seen = BTreeSet::new();
            let mut got = Vec::new();
            for e in list {
                assert!(seen.insert(e.var), "{name}: duplicate {:?}", e.var);
                let names = kiln_ast::dump::AstNames::for_debug_info_at(fe.ast, None, &[]);
                let mut qname = String::new();
                kiln_ast::types::TypeNames::write_decl_name(&names, e.var, true, &mut qname);
                if let Some((_, spec)) = fe.ast.spec_info(e.var) {
                    kiln_ast::types::write_arg_list_scoped_of(
                        &fe.ast.types,
                        &names,
                        e.var,
                        spec.print_args,
                        &mut qname,
                    );
                }
                got.push((qname, e.flags));
            }
            got.sort();
            (got, fe.ast.dump_var_def_insts())
        })
        .unwrap();
        let (got1, dump1) = r1.value.unwrap();
        let exp_vec: Vec<(String, u8)> =
            expected.iter().map(|&(k, f)| (k.to_owned(), f)).collect();
        assert_eq!(got1, exp_vec, "{name}: ordinary parse var_def_insts mismatch");

        // Second parse: static_init_facts enabled; every defined entry must have a fact,
        // and the set must be identical to the ordinary parse.
        let mut opts = FrontEndOptions::default();
        opts.static_init_facts = true;
        let r2 = run_front_end("kiln++", &cl, opts, |fe| {
            for e in fe.ast.templates.var_def_insts() {
                if (e.flags & (VarDefInst::UNDEFINED | VarDefInst::EXTERN_DECL)) == 0 {
                    assert!(
                        fe.ast.static_init_fact(e.var).is_some(),
                        "{name}: defined entry {:?} missing static_init_fact",
                        e.var
                    );
                }
            }
            fe.ast.dump_var_def_insts()
        })
        .unwrap();
        let dump2 = r2.value.unwrap();
        assert_eq!(dump1, dump2, "{name}: set changed with static_init_facts=true");
    }
}

#[test]
fn determinism_repeated_parses() {
    let src = r#"
int next();
template<int N> int v = next() + N;
template<class T> struct S { static inline int m = next(); };
int a = v<3> + v<1> + v<2> + S<double>::m + S<int>::m + S<char>::m;
"#;
    let d1 = dump_at("det1", src, "22", &[], true);
    let d2 = dump_at("det2", src, "22", &[], true);
    assert_eq!(d1, d2);
    assert_eq!(
        d1,
        "S<char>::m flags=TRIVIAL_DTOR\n\
         S<double>::m flags=TRIVIAL_DTOR\n\
         S<int>::m flags=TRIVIAL_DTOR\n\
         v<1> flags=TRIVIAL_DTOR\n\
         v<2> flags=TRIVIAL_DTOR\n\
         v<3> flags=TRIVIAL_DTOR\n"
    );
}

#[test]
fn error_recovery_and_reflection_routes() {
    let err_src = r#"
int bad = unknown_ident;
int next();
template<class T> int ok_v = next();
int good = ok_v<int>;
"#;
    assert_dump_both_err("error_recovery", err_src, &[], "ok_v<int> flags=TRIVIAL_DTOR\n");

    let refl_src = r#"
namespace std::meta { using info = decltype(^^int); }
template<class T> constexpr int rv = sizeof(T) + 7;
constexpr std::meta::info r = ^^rv<int>;
int use_r = [:r:];
"#;
    assert_dump_both(
        "reflection_splice",
        refl_src,
        &["-std=c++26", "-freflection"],
        "rv<int> flags=CONST_DECLARED,TRIVIAL_DTOR\n",
    );
}
