//! The run-time objects of P3491R3's `define_static_string` /
//! `define_static_array` / `define_static_object` (spec/reflection-values.md
//! §4.4, spec/abi.md, WP-479, WP-4293): each externally visible frozen
//! constant object is emitted once as a `linkonce_odr` COMDAT `@_ZTA<value>`
//! template parameter object with no `unnamed_addr` (matching GCC 16.1 and
//! [temp.param]/8 so equal objects share one address across translation units
//! at both compile time and run time), while TU-local objects stay `internal`
//! without `unnamed_addr`. An `ir` corpus test cannot pin this (those always
//! compare with clang, which has no reflection), so the IR and two-TU linking
//! are verified here.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn support() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/support").display().to_string()
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn run(cmd: &mut Command) -> Output {
    let o = cmd.output().unwrap();
    assert!(
        o.status.success(),
        "{cmd:?}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

/// The intrinsics `define_static_*` are built on, declared directly so the
/// test does not depend on the library header.
const SRC: &str = r#"
namespace std::meta {
using info = decltype(^^int);
template <class T> consteval T extract(info r);
template <class R> consteval info __kiln_reflect_constant_string(R&& r);
template <class R> consteval info __kiln_reflect_constant_array(R&& r);
}
using namespace std::meta;
namespace { struct Local { int x; }; }
constexpr int arr[] = {3, 1, 4};
constexpr int same[] = {3, 1, 4};
constexpr Local loc[] = {{7}};
const char* s() { return extract<const char*>(__kiln_reflect_constant_string("hi there")); }
const char* lit() { return "hi there"; }
const int* a() { return extract<const int*>(__kiln_reflect_constant_array(arr)); }
const int* b() { return extract<const int*>(__kiln_reflect_constant_array(same)); }
constexpr const int* g = extract<const int*>(__kiln_reflect_constant_array(arr));
const int* c() { return g; }
const void* l() { return extract<const Local*>(__kiln_reflect_constant_array(loc)); }
"#;

fn emit(name: &str) -> (scratch::ScratchDir, String) {
    let d = scratch::scratch(name);
    std::fs::write(d.join("t.cpp"), SRC).unwrap();
    let o = Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", "-S", "-emit-llvm", "-o", "t.ll", "t.cpp"])
        .current_dir(&d)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ll = std::fs::read_to_string(d.join("t.ll")).unwrap();
    (d, ll)
}

fn globals(ll: &str) -> Vec<&str> {
    ll.lines().filter(|l| l.starts_with('@')).collect()
}

#[test]
fn static_objects_are_comdat_zta_unique_and_deterministic() {
    let (_dir, ll) = emit("a");
    let g = globals(&ll);
    // Promoted string is a linkonce_odr COMDAT _ZTA template parameter object
    // (no unnamed_addr, distinct from the private .str string literal).
    let str_sym = "_ZTAXtlA9_KcLS_104ELS_105ELS_32ELS_116ELS_104ELS_101ELS_114ELS_101EEE";
    let str_zta: Vec<_> = g.iter().filter(|l| l.starts_with(&format!("@{str_sym} = "))).collect();
    assert_eq!(str_zta.len(), 1, "{ll}");
    assert!(
        str_zta[0].contains("linkonce_odr")
            && str_zta[0].contains("c\"hi there\\00\"")
            && str_zta[0].contains(", comdat")
            && !str_zta[0].contains("unnamed_addr"),
        "{ll}"
    );
    let str_lit: Vec<_> = g.iter().filter(|l| l.starts_with("@.str = ")).collect();
    assert_eq!(str_lit.len(), 1, "{ll}");
    assert!(
        str_lit[0].contains("private unnamed_addr constant [9 x i8] c\"hi there\\00\""),
        "{ll}"
    );

    // One COMDAT _ZTA array object for equal contents, no unnamed_addr.
    let arr_sym = "_ZTAXtlA3_KiLi3ELi1ELi4EEE";
    let arr_zta: Vec<_> = g.iter().filter(|l| l.starts_with(&format!("@{arr_sym} = "))).collect();
    assert_eq!(arr_zta.len(), 1, "{ll}");
    assert!(
        arr_zta[0].contains("linkonce_odr")
            && arr_zta[0].contains("[i32 3, i32 1, i32 4]")
            && arr_zta[0].contains(", comdat")
            && !arr_zta[0].contains("unnamed_addr"),
        "{ll}"
    );

    // TU-local constant array stays internal without unnamed_addr.
    let loc_sym = "_ZTAXtlA1_KN12_GLOBAL__N_15LocalEtlS0_Li7EEEE";
    let loc_zta: Vec<_> = g.iter().filter(|l| l.starts_with(&format!("@{loc_sym} = "))).collect();
    assert_eq!(loc_zta.len(), 1, "{ll}");
    assert!(
        loc_zta[0].starts_with(&format!("@{loc_sym} = internal constant "))
            && !loc_zta[0].contains("unnamed_addr"),
        "{ll}"
    );

    let s_body = ll.split("@_Z1sv()").nth(1).unwrap_or("");
    assert!(s_body.lines().take(4).any(|l| l.contains(&format!("ret ptr @{str_sym}"))), "{ll}");
    let lit_body = ll.split("@_Z3litv()").nth(1).unwrap_or("");
    assert!(lit_body.lines().take(4).any(|l| l.contains("ret ptr @.str")), "{ll}");
    for f in ["a", "b"] {
        let body = ll.split(&format!("@_Z1{f}v()")).nth(1).unwrap_or("");
        assert!(
            body.lines().take(4).any(|l| l.contains(&format!("ret ptr @{arr_sym}"))),
            "{f}: {ll}"
        );
    }
    // The names do not depend on the run.
    let (_dir, again) = emit("b");
    assert_eq!(globals(&again), g);
}

const TWO_TU_HEADER: &str = r#"#pragma once
#include "kiln_meta.h"

struct S {
  int x;
  int y;
};

constexpr int a1[] = {10, 20};
constexpr int a2[] = {10, 21};
constexpr int b1[] = {10, 20};

inline constexpr auto sp1 = std::define_static_array(a1);
inline constexpr auto sp2 = std::define_static_array(a2);
inline constexpr const char* st1 = std::define_static_string("alpha");
inline constexpr const char* st2 = std::define_static_string("beta");
inline constexpr const S* so_cls1 = std::define_static_object(S{7, 8});
inline constexpr const S* so_cls2 = std::define_static_object(S{7, 9});
inline constexpr const int* so_int1 = std::define_static_object(42);
inline constexpr const int* so_int2 = std::define_static_object(43);
inline constexpr const int (*so_arr1)[2] = std::define_static_object(a1);
inline constexpr const int (*so_arr2)[2] = std::define_static_object(a2);

template <const int* P>
bool same_int(const int* q) {
  return P == q;
}
template <const char* P>
bool same_str(const char* q) {
  return P == q;
}
template <const S* P>
bool same_cls(const S* q) {
  return P == q;
}
template <const int (*P)[2]>
bool same_arr(const int (*q)[2]) {
  return P == q;
}

const int* get2_arr();
const int* get2_arr_b1();
const int* get2_arr2();
const char* get2_str();
const char* get2_str2();
const S* get2_cls();
const S* get2_cls2();
const int* get2_int();
const int* get2_int2();
const int (*get2_so_arr())[2];
bool tu2_same_arr(const int* q);
bool tu2_same_str(const char* q);
bool tu2_same_cls(const S* q);
bool tu2_same_int(const int* q);
bool tu2_same_so_arr(const int (*q)[2]);
"#;

const TWO_TU_1: &str = r#"#include "common.h"
#include <cstdio>

// Compile-time checks must agree with runtime checks across both TUs.
static_assert(sp1.data() == std::define_static_array(b1).data());
static_assert(sp1.data() != sp2.data());
static_assert(st1 == std::define_static_string("alpha"));
static_assert(st1 != st2);
static_assert(so_cls1 == std::define_static_object(S{7, 8}));
static_assert(so_cls1 != so_cls2);
static_assert(so_int1 == std::define_static_object(42));
static_assert(so_int1 != so_int2);
static_assert(so_arr1 == std::define_static_object(b1));
static_assert(so_arr1 != so_arr2);

int main() {
  int ok = 1;
  ok &= same_int<sp1.data()>(get2_arr());
  ok &= (sp1.data() == get2_arr());
  ok &= (sp1.data() == get2_arr_b1());
  ok &= (sp1.data() == std::define_static_array(b1).data());
  ok &= !same_int<sp1.data()>(get2_arr2());
  ok &= (sp1.data() != get2_arr2());
  ok &= tu2_same_arr(sp1.data());

  ok &= same_str<st1>(get2_str());
  ok &= (st1 == get2_str());
  ok &= !same_str<st1>(get2_str2());
  ok &= (st1 != get2_str2());
  ok &= tu2_same_str(st1);

  ok &= same_cls<so_cls1>(get2_cls());
  ok &= (so_cls1 == get2_cls());
  ok &= !same_cls<so_cls1>(get2_cls2());
  ok &= (so_cls1 != get2_cls2());
  ok &= tu2_same_cls(so_cls1);

  ok &= same_int<so_int1>(get2_int());
  ok &= (so_int1 == get2_int());
  ok &= !same_int<so_int1>(get2_int2());
  ok &= (so_int1 != get2_int2());
  ok &= tu2_same_int(so_int1);

  ok &= same_arr<so_arr1>(get2_so_arr());
  ok &= (so_arr1 == get2_so_arr());
  ok &= (so_arr1 != so_arr2);
  ok &= tu2_same_so_arr(so_arr1);

  std::printf("%d\n", ok);
  return ok ? 0 : 1;
}
"#;

const TWO_TU_2: &str = r#"#include "common.h"

const int* get2_arr() { return sp1.data(); }
const int* get2_arr_b1() { return std::define_static_array(b1).data(); }
const int* get2_arr2() { return sp2.data(); }
const char* get2_str() { return st1; }
const char* get2_str2() { return st2; }
const S* get2_cls() { return so_cls1; }
const S* get2_cls2() { return so_cls2; }
const int* get2_int() { return so_int1; }
const int* get2_int2() { return so_int2; }
const int (*get2_so_arr())[2] { return so_arr1; }
bool tu2_same_arr(const int* q) { return same_int<sp1.data()>(q); }
bool tu2_same_str(const char* q) { return same_str<st1>(q); }
bool tu2_same_cls(const S* q) { return same_cls<so_cls1>(q); }
bool tu2_same_int(const int* q) { return same_int<so_int1>(q); }
bool tu2_same_so_arr(const int (*q)[2]) { return same_arr<so_arr1>(q); }
"#;

/// [temp.param]/8, [meta.reflection.array], [expr.eq]/3, [expr.const] (WP-4293):
/// two translation units sharing `define_static_array`, `define_static_string`,
/// and `define_static_object` in a header merge each `_ZTA` template parameter
/// object via COMDAT so pointer identity holds across TUs at both compile time
/// and run time (and distinct objects compare unequal).
#[test]
fn two_tu_define_static_pointer_identity() {
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let d = scratch::scratch("two-tu-define-static");
    std::fs::write(d.join("common.h"), TWO_TU_HEADER).unwrap();
    std::fs::write(d.join("tu1.cpp"), TWO_TU_1).unwrap();
    std::fs::write(d.join("tu2.cpp"), TWO_TU_2).unwrap();
    let inc = format!("-I{}", support());
    for tu in ["tu1.cpp", "tu2.cpp"] {
        run(Command::new(kilnpp())
            .args(["-std=c++26", "-freflection", &inc, "-c", tu])
            .current_dir(&d));
    }
    for obj in ["tu1.o", "tu2.o"] {
        let nm = run(Command::new("nm").arg(obj).current_dir(&d));
        let txt = String::from_utf8_lossy(&nm.stdout);
        let zta_syms: Vec<_> = txt
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace().rev();
                let name = w.next()?;
                let kind = w.next()?;
                name.starts_with("_ZTA").then_some((name, kind))
            })
            .collect();
        assert!(!zta_syms.is_empty(), "{obj}: no _ZTA globals found:\n{txt}");
        for (name, kind) in &zta_syms {
            assert!(
                matches!(*kind, "V" | "W"),
                "{obj}: _ZTA global {name} has linkage {kind}, expected weak (V/W):\n{txt}"
            );
        }
    }
    run(Command::new(kilnpp()).args(["tu1.o", "tu2.o", "-o", "prog"]).current_dir(&d));
    let out = run(&mut Command::new(d.join("prog")));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// Generates a shared binary `reflect_constant_array` DAG of depth `depth`
/// (`a_k = {p_{k-1}, p_{k-1}}`) rooted at `leaf_val` with identifier prefix
/// `pfx`. Depth 14 expands to > 4096 nodes (over `MAX_CONST_OBJECT_MANGLE_NODES`),
/// while depth 2 expands to 13 nodes (under cap).
fn dag_decls(pfx: &str, leaf_val: i32, depth: usize) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "constexpr int {pfx}_a0[] = {{{leaf_val}, 0}};\n\
         constexpr const int* {pfx}_p0 = std::meta::extract<const int*>(\
         std::meta::__kiln_reflect_constant_array({pfx}_a0));"
    );
    for i in 1..=depth {
        let prev = i - 1;
        let _ = writeln!(
            s,
            "constexpr const void* {pfx}_a{i}[] = {{{pfx}_p{prev}, {pfx}_p{prev}}};\n\
             constexpr const void* const* {pfx}_p{i} = std::meta::extract<const void* const*>(\
             std::meta::__kiln_reflect_constant_array({pfx}_a{i}));"
        );
    }
    s
}

const DAG_PRELUDE: &str = r"
namespace std::meta {
using info = decltype(^^int);
template <class T> consteval T extract(info r);
template <class R> consteval info __kiln_reflect_constant_array(R&& r);
}
template <const void* const* P>
__attribute__((noinline)) int dag_leaf(int depth) {
  const void* cur = P;
  for (int i = 0; i < depth; ++i) {
    cur = *static_cast<const void* const*>(cur);
  }
  return *static_cast<const int*>(cur);
}
";

/// Two distinct over-cap `reflect_constant_array` DAGs passed as template
/// arguments to one function template in a single TU must receive distinct
/// internal LLVM symbols and return distinct run-time results (WP-4293).
#[test]
fn over_cap_const_dag_single_tu_distinct() {
    let d = scratch::scratch("over-cap-dag-1tu");
    let mut src = String::from("#include <cstdio>\n");
    src.push_str(DAG_PRELUDE);
    src.push_str(&dag_decls("d1", 11, 14));
    src.push_str(&dag_decls("d2", 22, 14));
    src.push_str(
        r#"
int main() {
  int a = dag_leaf<d1_p14>(14);
  int b = dag_leaf<d2_p14>(14);
  bool distinct_fn = (&dag_leaf<d1_p14> != &dag_leaf<d2_p14>);
  std::printf("%d,%d,%d\n", a, b, distinct_fn ? 1 : 0);
  return (a == 11 && b == 22 && distinct_fn) ? 0 : 1;
}
"#,
    );
    std::fs::write(d.join("main.cpp"), src).unwrap();
    run(Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", "main.cpp", "-o", "prog"])
        .current_dir(&d));
    let out = run(&mut Command::new(d.join("prog")));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "11,22,1\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// Two distinct over-cap `reflect_constant_array` DAGs in separate TUs must
/// stay internal (no COMDAT merge across TUs) so each TU observes its own
/// specialization and result at run time (WP-4293).
#[test]
fn over_cap_const_dag_two_tu_no_comdat_merge() {
    let d = scratch::scratch("over-cap-dag-2tu");
    let mut tu1 = String::from("#include <cstdio>\n");
    tu1.push_str(DAG_PRELUDE);
    tu1.push_str(&dag_decls("t1", 11, 14));
    tu1.push_str(
        r#"
int from_tu2();
int main() {
  int a = dag_leaf<t1_p14>(14);
  int b = from_tu2();
  std::printf("%d,%d\n", a, b);
  return (a == 11 && b == 22) ? 0 : 1;
}
"#,
    );
    let mut tu2 = String::from(DAG_PRELUDE);
    tu2.push_str(&dag_decls("t2", 22, 14));
    tu2.push_str("int from_tu2() { return dag_leaf<t2_p14>(14); }\n");
    std::fs::write(d.join("tu1.cpp"), tu1).unwrap();
    std::fs::write(d.join("tu2.cpp"), tu2).unwrap();
    for tu in ["tu1.cpp", "tu2.cpp"] {
        run(Command::new(kilnpp()).args(["-std=c++26", "-freflection", "-c", tu]).current_dir(&d));
    }
    run(Command::new(kilnpp()).args(["tu1.o", "tu2.o", "-o", "prog"]).current_dir(&d));
    let out = run(&mut Command::new(d.join("prog")));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "11,22\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// Linkage check: an over-cap `reflect_constant_array` DAG specialization is
/// `internal` with no COMDAT, while an under-cap one stays `linkonce_odr` with
/// COMDAT and structural `_ZTA` mangling (WP-4293).
#[test]
fn over_cap_const_dag_linkage_internal_vs_under_cap_comdat() {
    let d = scratch::scratch("over-cap-dag-ir");
    let mut src = String::from(DAG_PRELUDE);
    src.push_str(&dag_decls("small", 7, 2));
    src.push_str(&dag_decls("big", 9, 14));
    src.push_str("int call_both() { return dag_leaf<small_p2>(2) + dag_leaf<big_p14>(14); }\n");
    std::fs::write(d.join("t.cpp"), src).unwrap();
    run(Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", "-S", "-emit-llvm", "-o", "t.ll", "t.cpp"])
        .current_dir(&d));
    let ll = std::fs::read_to_string(d.join("t.ll")).unwrap();
    let defs: Vec<&str> =
        ll.lines().filter(|l| l.starts_with("define ") && l.contains("@_Z8dag_leafI")).collect();
    assert_eq!(defs.len(), 2, "expected 2 dag_leaf specializations:\n{ll}");
    let under = defs
        .iter()
        .find(|l| l.contains("_ZTA"))
        .unwrap_or_else(|| panic!("expected under-cap _ZTA specialization:\n{defs:?}"));
    assert!(
        under.starts_with("define linkonce_odr ") && under.contains(" comdat"),
        "under-cap specialization should be linkonce_odr + comdat: {under}"
    );
    let over = defs
        .iter()
        .find(|l| l.contains("__kiln_const_"))
        .unwrap_or_else(|| panic!("expected over-cap __kiln_const_ specialization:\n{defs:?}"));
    assert!(
        over.starts_with("define internal ") && !over.contains("comdat"),
        "over-cap specialization should be internal without comdat: {over}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Generates a linear chain of `depth` nested `reflect_constant_array`
/// pointers (`c_k = {p_{k-1}}`, 1 element per level) rooted at `leaf_val`.
fn chain_decls(pfx: &str, leaf_val: i32, depth: usize) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "constexpr int {pfx}_a0[] = {{{leaf_val}, 0}};\n\
         constexpr const int* {pfx}_p0 = std::meta::extract<const int*>(\
         std::meta::__kiln_reflect_constant_array({pfx}_a0));"
    );
    for i in 1..=depth {
        let prev = i - 1;
        let _ = writeln!(
            s,
            "constexpr const void* {pfx}_a{i}[] = {{{pfx}_p{prev}}};\n\
             constexpr const void* const* {pfx}_p{i} = std::meta::extract<const void* const*>(\
             std::meta::__kiln_reflect_constant_array({pfx}_a{i}));"
        );
    }
    s
}

/// A chain longer than 64 nested `reflect_constant_array` pointers (depth 70,
/// total 141 expanded nodes <= 4096) has no depth-dependent divergence between
/// `Vis`'s shared memo and the mangler's walk: both shallow and deep
/// specializations agree on `linkonce_odr` + COMDAT + `_ZTA` mangling and run
/// cleanly (WP-4293).
#[test]
fn deep_const_pointer_chain_over_64_linkage_and_mangling_agree() {
    let d = scratch::scratch("deep-chain-70");
    let mut src = String::from("#include <cstdio>\n");
    src.push_str(DAG_PRELUDE);
    src.push_str(&chain_decls("ch", 42, 70));
    src.push_str(
        r#"
int main() {
  int shallow = dag_leaf<ch_p5>(5);
  int deep = dag_leaf<ch_p70>(70);
  std::printf("%d,%d\n", shallow, deep);
  return (shallow == 42 && deep == 42) ? 0 : 1;
}
"#,
    );
    std::fs::write(d.join("t.cpp"), src).unwrap();
    run(Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", "-S", "-emit-llvm", "-o", "t.ll", "t.cpp"])
        .current_dir(&d));
    let ll = std::fs::read_to_string(d.join("t.ll")).unwrap();
    let defs: Vec<&str> =
        ll.lines().filter(|l| l.starts_with("define ") && l.contains("@_Z8dag_leafI")).collect();
    assert_eq!(defs.len(), 2, "expected 2 dag_leaf specializations:\n{ll}");
    for def in &defs {
        assert!(
            def.starts_with("define linkonce_odr ")
                && def.contains(" comdat")
                && def.contains("_ZTA")
                && !def.contains("__kiln_const_"),
            "depth-70 chain specialization should be linkonce_odr + comdat + _ZTA: {def}"
        );
    }
    run(Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", "t.cpp", "-o", "prog"])
        .current_dir(&d));
    let out = run(&mut Command::new(d.join("prog")));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42,42\n");
    let _ = std::fs::remove_dir_all(&d);
}
