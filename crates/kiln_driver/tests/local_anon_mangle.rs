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

/// Blanks the embedded source of module BMI `pcm` and writes the result to
/// `out`, proving the importer genuinely builds from `SECTION_IMAGE`.
fn blank_bmi_source(dir: &Path, pcm: &str, out: &str) {
    use kiln_pp::bmi;
    let mut c = bmi::read(&std::fs::read(dir.join(pcm)).unwrap()).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    std::fs::write(dir.join(out), bmi::write(&c)).unwrap();
}

/// Runs `prog` in `dir`, asserts success and no panic, and returns
/// `(stdout, stderr)`.
fn run_ok_both(dir: &Path, prog: &Path, args: &[&str]) -> (String, String) {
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
    (stdout, stderr)
}

/// All defined and declared `_Z*` symbols in LLVM IR text `ir`.
fn ir_mangled_syms(ir: &str) -> BTreeSet<String> {
    let mut syms = BTreeSet::new();
    for line in ir.lines() {
        if !(line.starts_with("define ") || line.starts_with("declare ") || line.starts_with("@_Z"))
        {
            continue;
        }
        if let Some(at) = line.find('@') {
            let rest = &line[at + 1..];
            let end = rest.find(['(', ' ', ',']).unwrap_or(rest.len());
            let sym = rest[..end].trim_matches('"');
            if sym.starts_with("_Z") {
                syms.insert(sym.to_owned());
            }
        }
    }
    syms
}

const STAGE3_HEADER_FIXTURE: &str = r"
#pragma once
template <class T> int take(T) {
    static int sl = 1;
    return sl++;
}
template <class T> int after(T) { return 2; }
template <class T> int pin_fn(T) { return 3; }
template <class T> int late_take(T);
template <class T> constexpr int deep_ce(T) { return 7; }
template <class T> constexpr int mid_ce(T x) { return deep_ce(x) + 1; }
template <class T> int vt = sizeof(T);
template <class T> struct Box { static int val; };
template <class T> int Box<T>::val = sizeof(T) + 4;

template <class T> int rec_all() {
    typedef struct {
        int p = pin_fn(this);
        int c = init();
        constexpr int init() const { return mid_ce(this); }
        virtual int v() { return take(*this); }
        int g() {
            typedef struct {
                int k() { return take(*this); }
            } L2;
            L2 l2;
            return p + c + v() + l2.k() + after(l2) + late_take(*this)
                   + vt<decltype(*this)> + Box<decltype(*this)>::val;
        }
    } L1;
    L1 l1;
    return l1.g() + after(l1);
}

template <class T> int rec_alias() {
    using A = struct {
        int g() { return take(*this); }
    };
    A a;
    return a.g() + after(a);
}

template <class T> constexpr int ce_rec() {
    typedef struct {
        constexpr int g() const { return deep_ce(this); }
    } L;
    return L{}.g();
}

constexpr int K = ce_rec<int>();
inline int from_header() { return K + rec_all<int>() + rec_alias<int>(); }
";

/// WP-4263 Stage 3: 5-way PCH / header-unit equality across plain `#include`,
/// PCH replay, PCH snapshot (verified restored), header unit BMI kind-1, and
/// header unit BMI kind-2 (`SECTION_CONSTS`), covering `typedef struct`,
/// `using L = struct`, NSDMI pin, `constexpr` local method (MED-2), nested
/// `L1`/`L2` windows, virtual/vtable, variable templates, static data members,
/// static locals, and consumer-TU late definitions (`late_take`).
#[test]
fn stage3_header_five_way_equality() {
    let d = scratch::scratch("wp4263_s3_header_5way");
    let body = r"
template <class T> int after_hdr(T) { return 5; }
template <class T> int late_take(T x) { return after_hdr(x); }
int main() { return from_header() + rec_all<long>() + rec_alias<long>(); }
";
    std::fs::write(d.join("h.h"), STAGE3_HEADER_FIXTURE).unwrap();
    std::fs::write(d.join("u_inc.cpp"), format!("#include \"h.h\"\n{body}")).unwrap();
    std::fs::write(d.join("u_pch.cpp"), body).unwrap();
    std::fs::write(d.join("u_hu.cpp"), format!("import \"h.h\";\n{body}")).unwrap();

    let k = kilnpp();
    run_ok(&d, &k, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
    run_ok(
        &d,
        &k,
        &["-std=c++20", "-fkiln-bmi-kind=1", "-fmodule-header=user", "h.h", "-o", "hu1.pcm"],
    );
    let (_, hu2_err) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-v", "-fkiln-bmi-kind=2", "-fmodule-header=user", "h.h", "-o", "hu2.pcm"],
    );
    assert!(
        hu2_err.contains("as kind 2"),
        "expected kind-2 header unit for constexpr K:\n{hu2_err}"
    );

    let (plain_ir, _) =
        run_ok_both(&d, &k, &["-std=c++20", "-S", "-emit-llvm", "u_inc.cpp", "-o", "-"]);
    let (pch_replay_ir, _) = run_ok_both(
        &d,
        &k,
        &[
            "-std=c++20",
            "-fno-kiln-pch-snapshot",
            "-include-pch",
            "h.pch",
            "-S",
            "-emit-llvm",
            "u_pch.cpp",
            "-o",
            "-",
        ],
    );
    let (pch_snap_ir, pch_snap_err) = run_ok_both(
        &d,
        &k,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-pch-snapshot",
            "-include-pch",
            "h.pch",
            "-S",
            "-emit-llvm",
            "u_pch.cpp",
            "-o",
            "-",
        ],
    );
    assert!(
        pch_snap_err.contains("restored PCH snapshot") || !pch_snap_err.contains("replaying"),
        "expected PCH snapshot restore:\n{pch_snap_err}"
    );
    let (hu1_ir, _) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-fmodule-file=hu1.pcm", "-S", "-emit-llvm", "u_hu.cpp", "-o", "-"],
    );
    let (hu2_ir, _) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-fmodule-file=hu2.pcm", "-S", "-emit-llvm", "u_hu.cpp", "-o", "-"],
    );

    let plain = ir_mangled_syms(&plain_ir);
    assert!(plain.iter().any(|s| s.contains("Ut_")), "expected Ut_ symbols in {plain:#?}");
    assert!(plain.iter().any(|s| s.contains("2L1")), "expected 2L1 symbols in {plain:#?}");
    assert!(plain.iter().any(|s| s.contains("2L2")), "expected 2L2 symbols in {plain:#?}");
    assert!(plain.iter().any(|s| s.contains("1A")), "expected 1A alias symbols in {plain:#?}");
    assert_eq!(ir_mangled_syms(&pch_replay_ir), plain, "PCH replay differs from plain");
    assert_eq!(ir_mangled_syms(&pch_snap_ir), plain, "PCH snapshot differs from plain");
    assert_eq!(ir_mangled_syms(&hu1_ir), plain, "header-unit kind-1 differs from plain");
    assert_eq!(ir_mangled_syms(&hu2_ir), plain, "header-unit kind-2 differs from plain");
    let _ = std::fs::remove_dir_all(&d);
}

const STAGE3_MODULE_FIXTURE: &str = r"
export module m;
export template <class T> int take(T) {
    static int sl = 1;
    return sl++;
}
export template <class T> int after(T) { return 2; }
export template <class T> int pin_fn(T) { return 3; }
export template <class T> constexpr int deep_ce(T) { return 7; }
export template <class T> constexpr int mid_ce(T x) { return deep_ce(x) + 1; }
export template <class T> int vt = sizeof(T);
export template <class T> struct Box { static int val; };
template <class T> int Box<T>::val = sizeof(T) + 4;

export template <class T> int rec_all() {
    typedef struct {
        int p = pin_fn(this);
        int c = init();
        constexpr int init() const { return mid_ce(this); }
        virtual int v() { return take(*this); }
        int g() {
            auto gl = [](auto x) { return take(x); };
            typedef struct {
                int k() { return take(*this); }
            } L2;
            L2 l2;
            return p + c + v() + gl(*this) + l2.k() + after(l2)
                   + vt<decltype(*this)> + Box<decltype(*this)>::val;
        }
    } L1;
    L1 l1;
    return l1.g() + after(l1);
}

export template <class T> int rec_alias_and_multi() {
    using A1 = struct { int g() { return take(*this); } };
    typedef struct { int h() { return take(*this); } } A2;
    A1 a1;
    A2 a2;
    return a1.g() + a2.h() + after(a1) + after(a2);
}

export template <class T> struct CT {
    int mf() {
        typedef struct { int g() { return take(*this); } } L;
        L l;
        return l.g() + after(l);
    }
    template <class U> static int smf() {
        typedef struct { int g() { return take(*this); } } L;
        L l;
        return l.g() + after(l);
    }
};
template struct CT<int>;

export template <class T> constexpr int ce_rec() {
    typedef struct {
        constexpr int g() const { return deep_ce(this); }
    } L;
    return L{}.g();
}
export constexpr int K = ce_rec<int>();

export template <class T> const void *addr_of_take() {
    typedef struct {
        int g() { return take(*this); }
    } L;
    L l;
    (void)l.g();
    int (*fn)(L) = &take<L>;
    return reinterpret_cast<const void *>(fn);
}

export inline int from_mod_inline() {
    CT<int> ct;
    return K + rec_all<int>() + rec_alias_and_multi<int>() + ct.mf() + CT<int>::smf<int>();
}
export const void *from_mod_obj() { return addr_of_take<int>(); }
";

/// WP-4263 Stage 3: named-module BMI persistence across kind-1, kind-2 replay,
/// and kind-2 declaration image (`-fkiln-bmi-image` with blanked source), plus
/// two-TU link-and-run ODR unity between `m.o` and an image-imported consumer.
#[test]
fn stage3_module_bmi_three_way_and_link_odr() {
    let d = scratch::scratch("wp4263_s3_mod_3way");
    let user_src = r#"
#include <cstdio>
import m;
int main() {
    CT<long> ct;
    int total = from_mod_inline() + rec_all<long>() + rec_alias_and_multi<long>()
                + ct.mf() + CT<long>::smf<long>();
    const void *p1 = from_mod_obj();
    const void *p2 = addr_of_take<int>();
    std::printf("same=%d total=%d\n", p1 == p2 ? 1 : 0, total > 0 ? 1 : 0);
    return p1 == p2 ? 0 : 1;
}
"#;
    std::fs::write(d.join("m.cppm"), STAGE3_MODULE_FIXTURE).unwrap();
    std::fs::write(d.join("u.cpp"), user_src).unwrap();

    let k = kilnpp();
    let (_, pre_err) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "k2.pcm"],
    );
    assert!(
        pre_err.contains("with a declaration image"),
        "expected declaration image for module m:\n{pre_err}"
    );
    assert!(!pre_err.contains("no declaration image"), "unexpected fallback:\n{pre_err}");
    run_ok(&d, &k, &["-std=c++20", "-fkiln-bmi-kind=1", "--precompile", "m.cppm", "-o", "k1.pcm"]);
    blank_bmi_source(&d, "k2.pcm", "blank.pcm");

    let emit = |args: &[&str]| {
        run_ok_both(
            &d,
            &k,
            &[&["-std=c++20"], args, &["-S", "-emit-llvm", "u.cpp", "-o", "-"]].concat(),
        )
    };
    let (kind1_ir, _) = emit(&["-fno-kiln-bmi-image", "-fmodule-file=m=k1.pcm"]);
    let (replay_ir, _) = emit(&["-fno-kiln-bmi-image", "-fmodule-file=m=k2.pcm"]);
    let (image_ir, import_err) = emit(&["-v", "-fkiln-bmi-image", "-fmodule-file=m=blank.pcm"]);
    assert!(
        import_err.contains("imported 'm' from its declaration image"),
        "expected import from declaration image:\n{import_err}"
    );

    let syms_kind1 = ir_mangled_syms(&kind1_ir);
    assert!(
        syms_kind1.iter().any(|s| s.contains("Ut_")),
        "expected Ut_ symbols in {syms_kind1:#?}"
    );
    assert!(
        syms_kind1.iter().any(|s| s.contains("_ZTV") && s.contains("2L1")),
        "expected 2L1 vtable"
    );
    assert!(
        syms_kind1.iter().any(|s| s.contains("2sl") && s.contains("2L1")),
        "expected 2L1 static local"
    );
    assert_eq!(ir_mangled_syms(&replay_ir), syms_kind1, "BMI kind-2 replay differs from kind-1");
    assert_eq!(
        ir_mangled_syms(&image_ir),
        syms_kind1,
        "BMI kind-2 image (blanked) differs from kind-1"
    );

    run_ok(&d, &k, &["-std=c++20", "-c", "k2.pcm", "-o", "m.o"]);
    run_ok(
        &d,
        &k,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fmodule-file=m=blank.pcm",
            "-c",
            "u.cpp",
            "-o",
            "u.o",
        ],
    );
    let m_syms = defined_syms_matching(&d, "m.o", "addr_of_take");
    let u_syms = defined_syms_matching(&d, "u.o", "addr_of_take");
    assert!(!m_syms.is_empty(), "expected addr_of_take symbols in m.o");
    assert_eq!(m_syms, u_syms, "m.o and image-imported u.o disagree on mangled names");

    run_ok(&d, &k, &["m.o", "u.o", "-o", "prog"]);
    let out = run_ok(&d, &d.join("prog"), &[]);
    assert_eq!(out.trim(), "same=1 total=1");
    let _ = std::fs::remove_dir_all(&d);
}

const STAGE3_IMPL_IFACE_FIXTURE: &str = r"
export module m;
export template <class T> int late_take(T);
export template <class T> int rec_inline() {
    typedef struct {
        int g() { return late_take(*this); }
    } L;
    return L{}.g();
}
export template <class T> constexpr int rec_ce(bool call_late) {
    typedef struct {
        constexpr int g(bool c) const { return c ? late_take(*this) : 1; }
    } L;
    return L{}.g(call_late);
}
export constexpr int K = rec_ce<int>(false);
export inline int from_m() { return rec_inline<int>(); }
export int entry_in_iface() { return rec_inline<int>(); }
export int entry_in_impl();
";

/// WP-4263 Stage 3: module implementation unit (`module m;`) defining a
/// template (`late_take`) declared in the interface and referenced from `L::g`
/// under both `inline` and `constexpr` callers; kind-1, kind-2 replay, and
/// kind-2 blanked-source image must emit identical `Ut_` symbols and link
/// cleanly with `m.o`.
#[test]
fn stage3_module_impl_unit_late_def_bmi_image() {
    let d = scratch::scratch("wp4263_s3_mod_impl");
    let impl_src = r"
module m;
template <class T> int after_mod(T) { return 5; }
template <class T> int late_take(T x) { return after_mod(x); }
int entry_in_impl() { return K + from_m() + rec_ce<int>(true); }
";
    let main_src = r"
import m;
int main() { return (entry_in_iface() == 5 && entry_in_impl() == 11) ? 0 : 1; }
";
    std::fs::write(d.join("m.cppm"), STAGE3_IMPL_IFACE_FIXTURE).unwrap();
    std::fs::write(d.join("m_impl.cpp"), impl_src).unwrap();
    std::fs::write(d.join("main.cpp"), main_src).unwrap();

    let k = kilnpp();
    let (_, pre_err) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "k2.pcm"],
    );
    assert!(pre_err.contains("with a declaration image"), "expected image:\n{pre_err}");
    run_ok(&d, &k, &["-std=c++20", "-fkiln-bmi-kind=1", "--precompile", "m.cppm", "-o", "k1.pcm"]);
    blank_bmi_source(&d, "k2.pcm", "blank.pcm");

    let emit = |args: &[&str]| {
        run_ok_both(
            &d,
            &k,
            &[&["-std=c++20"], args, &["-S", "-emit-llvm", "m_impl.cpp", "-o", "-"]].concat(),
        )
    };
    let (kind1_ir, _) = emit(&["-fno-kiln-bmi-image", "-fmodule-file=m=k1.pcm"]);
    let (replay_ir, _) = emit(&["-fno-kiln-bmi-image", "-fmodule-file=m=k2.pcm"]);
    let (image_ir, import_err) = emit(&["-v", "-fkiln-bmi-image", "-fmodule-file=m=blank.pcm"]);
    assert!(
        import_err.contains("imported 'm' from its declaration image"),
        "expected image import in impl unit:\n{import_err}"
    );
    let syms_kind1 = ir_mangled_syms(&kind1_ir);
    assert!(
        syms_kind1.iter().any(|s| s.contains("after_mod") && s.contains("Ut_")),
        "expected Ut_ on after_mod in {syms_kind1:#?}"
    );
    assert_eq!(ir_mangled_syms(&replay_ir), syms_kind1, "impl unit k2-replay differs from k1");
    assert_eq!(ir_mangled_syms(&image_ir), syms_kind1, "impl unit k2-image differs from k1");

    run_ok(&d, &k, &["-std=c++20", "-c", "k2.pcm", "-o", "m.o"]);
    for (src, obj) in [("m_impl.cpp", "m_impl.o"), ("main.cpp", "main.o")] {
        run_ok(
            &d,
            &k,
            &["-std=c++20", "-fkiln-bmi-image", "-fmodule-file=m=blank.pcm", "-c", src, "-o", obj],
        );
    }
    run_ok(&d, &k, &["m.o", "m_impl.o", "main.o", "-o", "prog"]);
    run_ok(&d, &d.join("prog"), &[]);
    let _ = std::fs::remove_dir_all(&d);
}

/// WP-4263 Stage 3: a consumer TU combining a restored PCH snapshot AND a
/// blanked-source BMI declaration image emits the exact same symbol set as
/// plain `#include` + BMI kind-1.
#[test]
fn stage3_pch_snapshot_plus_bmi_image_combined() {
    let d = scratch::scratch("wp4263_s3_pch_plus_bmi");
    let header = r"
#pragma once
template <class T> int h_take(T) { static int sl = 1; return sl++; }
template <class T> int h_after(T) { return 2; }
template <class T> int h_rec() {
    typedef struct { int g() { return h_take(*this); } } L;
    L l;
    return l.g() + h_after(l);
}
inline int from_pch() { return h_rec<int>(); }
";
    let mod_src = r"
export module m;
export template <class T> int m_take(T) { static int sl = 1; return sl++; }
export template <class T> int m_after(T) { return 2; }
export template <class T> int m_rec() {
    using L = struct { int g() { return m_take(*this); } };
    L l;
    return l.g() + m_after(l);
}
export inline int from_mod() { return m_rec<int>(); }
";
    let u_body = "import m;\nint main() { return from_pch() + h_rec<long>() + from_mod() + m_rec<long>(); }\n";
    std::fs::write(d.join("h.h"), header).unwrap();
    std::fs::write(d.join("m.cppm"), mod_src).unwrap();
    std::fs::write(d.join("u_inc.cpp"), format!("#include \"h.h\"\n{u_body}")).unwrap();
    std::fs::write(d.join("u_pch.cpp"), u_body).unwrap();

    let k = kilnpp();
    run_ok(&d, &k, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
    run_ok(&d, &k, &["-std=c++20", "-fkiln-bmi-kind=1", "--precompile", "m.cppm", "-o", "m1.pcm"]);
    let (_, m2_err) = run_ok_both(
        &d,
        &k,
        &["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m2.pcm"],
    );
    assert!(m2_err.contains("with a declaration image"), "expected image:\n{m2_err}");
    blank_bmi_source(&d, "m2.pcm", "blank.pcm");

    let (base_ir, _) = run_ok_both(
        &d,
        &k,
        &[
            "-std=c++20",
            "-fno-kiln-bmi-image",
            "-fmodule-file=m=m1.pcm",
            "-S",
            "-emit-llvm",
            "u_inc.cpp",
            "-o",
            "-",
        ],
    );
    let (comb_ir, comb_err) = run_ok_both(
        &d,
        &k,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-pch-snapshot",
            "-include-pch",
            "h.pch",
            "-fkiln-bmi-image",
            "-fmodule-file=m=blank.pcm",
            "-S",
            "-emit-llvm",
            "u_pch.cpp",
            "-o",
            "-",
        ],
    );
    assert!(
        comb_err.contains("imported 'm' from its declaration image"),
        "expected declaration image import:\n{comb_err}"
    );
    assert_eq!(
        ir_mangled_syms(&comb_ir),
        ir_mangled_syms(&base_ir),
        "PCH snapshot + BMI image differs from plain include + BMI kind-1"
    );
    let _ = std::fs::remove_dir_all(&d);
}
