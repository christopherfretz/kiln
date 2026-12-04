//! Two-TU ODR link-and-run tests and STL symbol-set parity for WP-4263 Stage 2
//! (order-independent unnamed local class linkage-name suppression).
//!
//! Every two-TU ODR test compiles two translation units with `kiln++`, verifies
//! with `nm` that both object files define the exact same mangled names for
//! their shared entities, links them into a native executable, runs it, and
//! asserts that function pointers, variable addresses, and static-local state
//! unify across the two TUs (`same=1`).
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn run_ok(dir: &Path, prog: &Path, args: &[&str]) -> String {
    let o = Command::new(prog)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", prog.display()));
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(
        o.status.success(),
        "{} {:?} failed (code {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        prog.display(),
        args,
        o.status.code()
    );
    assert!(!stderr.contains("panicked"), "{} panicked:\n{stderr}", prog.display());
    stdout
}

/// Defined `_Z*` symbols in object file `obj` whose name contains `needle`,
/// extracted with `nm -g --defined-only -P` (falls back to `llvm-nm` if `nm`
/// is unavailable).
fn defined_syms_matching(dir: &Path, obj: &str, needle: &str) -> BTreeSet<String> {
    let nm = ["nm", "llvm-nm-22", "llvm-nm-19", "llvm-nm"]
        .into_iter()
        .find(|p| Command::new(p).arg("--version").output().is_ok())
        .expect("nm or llvm-nm must be installed");
    let out = run_ok(dir, Path::new(nm), &["-g", "--defined-only", "-P", obj]);
    out.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|sym| sym.starts_with("_Z") && sym.contains(needle))
        .map(ToOwned::to_owned)
        .collect()
}

/// Compiles `tu1.cpp` and `tu2.cpp` with `kiln++`, verifies their shared
/// symbol sets matching `sym_filter` are identical, links and runs them, and
/// checks that stdout equals `expected_stdout`.
fn check_two_tu_odr(
    name: &str,
    header: &str,
    tu1: &str,
    tu2: &str,
    sym_filter: &str,
    expected_stdout: &str,
) {
    let d = scratch::scratch(&format!("wp4263_{name}"));
    std::fs::write(d.join("common.h"), header).unwrap();
    std::fs::write(d.join("tu1.cpp"), tu1).unwrap();
    std::fs::write(d.join("tu2.cpp"), tu2).unwrap();

    let k = kilnpp();
    run_ok(&d, &k, &["-std=c++20", "-c", "tu1.cpp", "-o", "tu1.o"]);
    run_ok(&d, &k, &["-std=c++20", "-c", "tu2.cpp", "-o", "tu2.o"]);

    let s1 = defined_syms_matching(&d, "tu1.o", sym_filter);
    let s2 = defined_syms_matching(&d, "tu2.o", sym_filter);
    assert!(!s1.is_empty(), "{name}: expected non-empty shared symbol set matching '{sym_filter}'");
    assert_eq!(s1, s2, "{name}: TU1 and TU2 disagree on mangled symbol names");

    run_ok(&d, &k, &["tu1.o", "tu2.o", "-o", "prog"]);
    let out = run_ok(&d, &d.join("prog"), &[]);
    assert_eq!(out.trim(), expected_stdout, "{name}: unexpected program output");
    let _ = std::fs::remove_dir_all(&d);
}

/// WP-4263 §2.4 D1 / §3 `odr_late`: TU1 defines `take` BEFORE `rec<int>`'s
/// window runs; TU2 defines `take` AFTER `rec<int>`'s window runs. Clang 22
/// splits `take` into `Ut_` vs `1L` (`same=0`); kiln produces `Ut_` in both
/// TUs (`same=1`).
#[test]
fn odr_late_definition() {
    let header = r"
template <class T> int take(T);
template <class T> auto rec() {
    typedef struct {
        int g() { return take(*this); }
    } L;
    L l;
    (void)l.g();
    int (*fn)(L) = &take<L>;
    return reinterpret_cast<void *>(fn);
}
";
    let tu1 = r#"
#include <cstdio>
template <class T> int take(T) { return 1; }
#include "common.h"
void *from_tu2();
int main() {
    void *p1 = rec<int>();
    void *p2 = from_tu2();
    std::printf("same=%d\n", p1 == p2 ? 1 : 0);
    return p1 == p2 ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
void *from_tu2() { return rec<int>(); }
template <class T> int take(T) { return 1; }
"#;
    check_two_tu_odr("odr_late", header, tu1, tu2, "take", "same=1");
}

/// WP-4263 §3 `odr` (lazy generic lambda): generic lambda written inside
/// `L::g`, instantiated lazily outside the window in different TU orders.
#[test]
fn odr_lazy_generic_lambda() {
    let header = r"
template <class F> void *fn_addr(F) {
    static int tag = 0;
    return &tag;
}
template <class T> auto make_gl() {
    typedef struct {
        auto g() {
            return [](auto x) {
                static int counter = 0;
                return ++counter + sizeof(x);
            };
        }
    } L;
    return L{}.g();
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
int call_tu2();
int main() {
    auto gl = make_gl<int>();
    int a = gl(1);
    int b = call_tu2();
    std::printf("same=%d\n", (a == 5 && b == 6) ? 1 : 0);
    return (a == 5 && b == 6) ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
int call_tu2() {
    auto gl = make_gl<int>();
    return gl(1);
}
"#;
    check_two_tu_odr("odr_lazy_gl", header, tu1, tu2, "make_gl", "same=1");
}

/// WP-4263 §3 `odr2` (recursive instantiation): `rec<0>` passes `L0` to
/// `rec<1>`, whose `L1::g` calls `take(L0{})`; TU1 and TU2 force `rec<1>` and
/// `rec<0>` in different orders.
#[test]
fn odr_recursive_instantiation() {
    let header = r"
template <class T> int take(T) {
    static int calls = 0;
    return ++calls;
}
template <int D, class T> int rec(T x) {
    typedef struct {
        int g(T y) {
            if constexpr (D == 1) return take(y);
            return 0;
        }
    } L;
    L l;
    if constexpr (D == 0) return rec<1>(l);
    return l.g(x);
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
int from_tu2();
using ForceFirst = decltype(rec<0>(0));
int main() {
    int a = rec<0>(0);
    int b = from_tu2();
    std::printf("same=%d\n", (a == 1 && b == 2) ? 1 : 0);
    return (a == 1 && b == 2) ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
int from_tu2() { return rec<0>(0); }
"#;
    check_two_tu_odr("odr_rec", header, tu1, tu2, "take", "same=1");
}

/// WP-4263 §3 order permutations:
/// (a) TU1 uses `take<R>` before calling `r.g()`, TU2 calls `r.g()` first;
/// (b) TU1 forces `rec<int>` through `decltype` at namespace scope, TU2
/// through a call at the end of the TU.
#[test]
fn odr_order_permutations() {
    let header = r"
template <class T> int take(T) {
    static int n = 0;
    return ++n;
}
template <class T> auto rec() {
    typedef struct {
        int g() { return take(*this); }
    } R;
    return R{};
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
using R = decltype(rec<int>());
int from_tu2();
int main() {
    R r = rec<int>();
    int a = take(r);
    int b = r.g();
    int c = from_tu2();
    std::printf("same=%d\n", (a == 1 && b == 2 && c == 7) ? 1 : 0);
    return (a == 1 && b == 2 && c == 7) ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
int from_tu2() {
    auto r = rec<int>();
    int x = r.g();
    int y = take(r);
    return x + y;
}
"#;
    check_two_tu_odr("odr_order", header, tu1, tu2, "take", "same=1");
}

/// WP-4263 §3 constant-evaluation order permutation: TU1 has a namespace-scope
/// `constexpr` use of a function `ctake<int>` that a tagged body also calls;
/// TU2 does not. Both TUs must emit identical symbols and share the function.
#[test]
fn odr_constexpr_pre_instantiation() {
    let header = r"
template <class T> constexpr int ctake(T) { return sizeof(T) + 10; }
template <class T> auto rec() {
    typedef struct {
        struct N {};
        int g() {
            int arr[ctake(N{})];
            return static_cast<int>(sizeof(arr) / sizeof(int));
        }
    } L;
    L l;
    (void)l.g();
    return l;
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
using L = decltype(rec<int>());
constexpr int pre = ctake(L::N{});
void *from_tu2();
int main() {
    int (*fn)(L::N) = &ctake<L::N>;
    void *p1 = reinterpret_cast<void *>(fn);
    void *p2 = from_tu2();
    std::printf("same=%d\n", (pre == 11 && p1 == p2) ? 1 : 0);
    return (pre == 11 && p1 == p2) ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
void *from_tu2() {
    auto l = rec<int>();
    using N = typename decltype(l)::N;
    int (*fn)(N) = &ctake<N>;
    return reinterpret_cast<void *>(fn);
}
"#;
    check_two_tu_odr("odr_constexpr", header, tu1, tu2, "ctake", "same=1");
}

/// WP-4263 §3 shared static local inside a tagged function: both TUs increment
/// the static local inside `bump<N>` (where `bump<N>` uses `Ut_` while its
/// static local uses `1L`); the counter must be shared across TUs.
#[test]
fn odr_shared_static_local() {
    let header = r"
template <class T> int bump(T) {
    static int counter = 0;
    return ++counter;
}
template <class T> int rec() {
    typedef struct {
        int g() {
            struct N {};
            return bump(N{});
        }
    } L;
    return L{}.g();
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
int from_tu2();
int main() {
    int a = rec<int>();
    int b = from_tu2();
    std::printf("same=%d\n", (a == 1 && b == 2) ? 1 : 0);
    return (a == 1 && b == 2) ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
int from_tu2() { return rec<int>(); }
"#;
    check_two_tu_odr("odr_static_local", header, tu1, tu2, "bump", "same=1");
}

/// WP-4263 §3 mixed kiln + clang 22 link-and-run parity check on rows 1/4/6/19
/// shapes (`L::g`, `take<N>`, `Box<N>::vf`, `vt<N>`, shared static local).
#[test]
fn mixed_kiln_clang22_link_parity() {
    let clang22 = Path::new("clang++-22");
    if Command::new(clang22).arg("--version").output().is_err() {
        return;
    }
    let d = scratch::scratch("wp4263_mixed_clang22");
    let header = r"
template <class T> int take(T) {
    static int sl = 0;
    return ++sl;
}
template <class T> struct Box {
    Box() {}
    virtual ~Box() {}
    virtual int vf() { return 7; }
};
template <class T> int vt = sizeof(T) + 5;

struct Probes {
    void *take_fn;
    void *vt_addr;
    int count;
    int vf_val;
};

template <class T> Probes run_rec() {
    typedef struct {
        Probes g() {
            struct N {};
            Box<N> b;
            int c = take(N{});
            return Probes{
                reinterpret_cast<void *>(&take<N>),
                reinterpret_cast<void *>(&vt<N>),
                c,
                b.vf(),
            };
        }
    } L;
    return L{}.g();
}
";
    let tu1 = r#"
#include <cstdio>
#include "common.h"
Probes from_clang();
int main() {
    Probes a = run_rec<int>();
    Probes b = from_clang();
    bool ok = a.take_fn == b.take_fn
        && a.vt_addr == b.vt_addr
        && a.count == 1
        && b.count == 2
        && a.vf_val == 7
        && b.vf_val == 7;
    std::printf("same=%d\n", ok ? 1 : 0);
    return ok ? 0 : 1;
}
"#;
    let tu2 = r#"
#include "common.h"
Probes from_clang() { return run_rec<int>(); }
"#;
    std::fs::write(d.join("common.h"), header).unwrap();
    std::fs::write(d.join("tu1.cpp"), tu1).unwrap();
    std::fs::write(d.join("tu2.cpp"), tu2).unwrap();

    let k = kilnpp();
    run_ok(&d, &k, &["-std=c++20", "-c", "tu1.cpp", "-o", "tu1.o"]);
    run_ok(
        &d,
        clang22,
        &["-std=c++20", "-Wno-non-c-typedef-for-linkage", "-c", "tu2.cpp", "-o", "tu2.o"],
    );

    let sk = defined_syms_matching(&d, "tu1.o", "run_rec");
    let sc = defined_syms_matching(&d, "tu2.o", "run_rec");
    assert_eq!(sk, sc, "kiln and clang++-22 disagree on shared symbol set");

    run_ok(&d, &k, &["tu1.o", "tu2.o", "-o", "prog"]);
    let out = run_ok(&d, &d.join("prog"), &[]);
    assert_eq!(out.trim(), "same=1", "mixed kiln + clang++-22 link failed ODR unity");
    let _ = std::fs::remove_dir_all(&d);
}

/// WP-4263 §2.7 & §3 a14 completeness check: STL (`std::vector`, `std::sort`,
/// `std::make_unique`) instantiated inside `L::g()` must produce the exact
/// same defined symbol set as clang++-22 (and clang++-19 when installed).
#[test]
fn stl_a14_exact_symbol_set() {
    let d = scratch::scratch("wp4263_stl_a14");
    let src = r"
#include <algorithm>
#include <memory>
#include <vector>

template <class T>
int rec() {
    typedef struct {
        int g() {
            struct N {
                int v;
                bool operator<(const N &o) const { return v < o.v; }
            };
            std::vector<N> vec;
            vec.push_back(N{3});
            vec.push_back(N{1});
            vec.push_back(N{2});
            std::sort(vec.begin(), vec.end());
            auto p = std::make_unique<N>(vec[0]);
            return p->v;
        }
    } L;
    L l;
    return l.g();
}

int main() { return rec<int>() - 1; }
";
    std::fs::write(d.join("a14.cpp"), src).unwrap();

    let extract_defined = |ir: &str| -> BTreeSet<String> {
        let mut syms = BTreeSet::new();
        for line in ir.lines() {
            if let Some(rest) = line.strip_prefix("define ")
                && let Some(at) = rest.find('@')
            {
                let name = &rest[at + 1..];
                let end = name.find('(').unwrap_or(name.len());
                let sym = name[..end].trim_matches('"');
                if sym.contains("rec") {
                    syms.insert(sym.to_owned());
                }
            }
        }
        syms
    };

    let k = kilnpp();
    let k_ir = run_ok(
        &d,
        &k,
        &["-std=c++20", "-fclang-compat=22", "-S", "-emit-llvm", "a14.cpp", "-o", "-"],
    );
    let k_syms = extract_defined(&k_ir);
    let ut_count = k_syms.iter().filter(|s| s.contains("Ut_")).count();
    let named_count = k_syms.iter().filter(|s| s.contains("1L")).count();
    assert!(ut_count >= 100, "expected >=100 Ut_ STL symbols, got {ut_count}");
    assert_eq!(named_count, 4, "expected 4 1L special/inheriting ctor symbols, got {named_count}");

    for oracle in ["clang++-22", "clang++-19"] {
        let p = Path::new(oracle);
        if Command::new(p).arg("--version").output().is_err() {
            continue;
        }
        let c_ir = run_ok(
            &d,
            p,
            &[
                "-std=c++20",
                "-Wno-non-c-typedef-for-linkage",
                "-S",
                "-emit-llvm",
                "a14.cpp",
                "-o",
                "-",
            ],
        );
        let c_syms = extract_defined(&c_ir);
        assert_eq!(k_syms, c_syms, "a14 STL symbol set differs from {oracle}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
