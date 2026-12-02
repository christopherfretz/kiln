//! C++26 erroneous values at run time (P2795R5, [basic.indet]; spec/codegen.md
//! §7r, §7y): which automatic variables kiln's codegen fills, under which
//! standard and `-ftrivial-auto-var-init` flags. The cases here are the
//! kiln-only ones: `tests/codegen/erroneous_init.cpp` and
//! `tests/codegen/auto_var_init_*.cpp` compare the fill itself with
//! clang's `-ftrivial-auto-var-init=zero|pattern`, which (unlike kiln's
//! C++26 default) also fills `[[indeterminate]]` variables.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Compiles `src` with `-S -emit-llvm -o -` plus `args` and returns the
/// output with its scratch directory.
fn emit(
    name: &str,
    src: &str,
    args: &[&str],
) -> (scratch::ScratchDir, Option<i32>, String, String) {
    let d = scratch::scratch(name);
    std::fs::write(d.join("t.cpp"), src).unwrap();
    let o: Output = Command::new(kilnpp())
        .args(["-S", "-emit-llvm", "-O0", "-o", "-"])
        .args(args)
        .arg("t.cpp")
        .current_dir(&d)
        .output()
        .unwrap();
    (
        d,
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// The body of `@name`'s definition (up to its closing brace).
fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let start = ir.find(&format!("@{name}(")).unwrap_or_else(|| panic!("no @{name} in\n{ir}"));
    let rest = &ir[start..];
    &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
}

fn fills(f: &str) -> usize {
    f.matches("!annotation").count()
}

const SRC: &str = "void use(void *);\n\
    struct P { char c; int i; };\n\
    struct C { int v; C() {} };\n\
    extern \"C\" void plain() { int x; int a[16]; P p; use(&x); use(a); use(&p); }\n\
    extern \"C\" void indet() { int x [[indeterminate]]; P p [[indeterminate]]; use(&x); use(&p); }\n\
    extern \"C\" void ctor() { C c; use(&c); }\n\
    extern \"C\" void big() { char b[4097]; char e[4096]; use(b); use(e); }\n";

#[test]
fn cxx26_fills_by_default() {
    let (_dir, code, ir, err) = emit("cxx26", SRC, &["-std=c++26"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{ir}");
    let p = body(&ir, "plain");
    assert_eq!(fills(p), 3, "{p}");
    assert!(p.contains("store i32 0, ptr %1, align 4, !annotation"), "{p}");
    // The array's alignment is the target's (4 on aarch64, 16 on x86_64).
    assert!(p.contains("call void @llvm.memset.p0.i64(ptr align "), "{p}");
    assert!(p.contains(" %2, i8 0, i64 64, i1 false), !annotation"), "{p}");
    assert!(ir.contains("!{!\"auto-init\"}"), "{ir}");
    // [dcl.attr.indet]: no erroneous value. A class whose constructor
    // leaves a member unwritten is filled first, as clang does.
    assert_eq!(fills(body(&ir, "indet")), 0);
    let c = body(&ir, "ctor");
    assert_eq!(fills(c), 1, "{c}");
    assert!(c.contains("i8 0, i64 4, i1 false), !annotation"), "{c}");
    // The 4096-byte limit: `e` (4096) is filled, `b` (4097) is not.
    let b = body(&ir, "big");
    assert_eq!(fills(b), 1, "{b}");
    assert!(b.contains("i8 0, i64 4096, i1 false), !annotation"), "{b}");
}

#[test]
fn cxx23_and_uninitialized_do_not_fill() {
    for (name, args) in [
        ("cxx23", &["-std=c++23"][..]),
        ("cxx17", &["-std=c++17"][..]),
        ("uninit", &["-std=c++26", "-ftrivial-auto-var-init=uninitialized"][..]),
    ] {
        let (_dir, code, ir, err) = emit(name, SRC, args);
        assert_eq!(code, Some(0), "{name}: {err}");
        assert!(!ir.contains("auto-init") && !ir.contains("llvm.memset"), "{name}:\n{ir}");
    }
    // The flag also turns the fill on before C++26 (clang's meaning).
    let (_dir, _, ir, _) = emit("cxx23zero", SRC, &["-std=c++23", "-ftrivial-auto-var-init=zero"]);
    assert_eq!(fills(body(&ir, "plain")), 3, "{ir}");
}

#[test]
fn max_size_and_remark() {
    let (_dir, code, ir, err) = emit("remark", SRC, &["-std=c++26", "-Rauto-var-init"]);
    assert_eq!(code, Some(0));
    assert!(
        err.contains(
            "remark: erroneous value of variable 'b' not written: its size (4097 bytes) exceeds \
             -ftrivial-auto-var-init-max-size=4096 [-Rauto-var-init]"
        ),
        "{err}"
    );
    assert_eq!(err.matches("remark:").count(), 1, "{err}");
    // 0 is no limit, as for clang; a smaller limit leaves `a` (64) alone.
    let (_dir, _, ir0, _) =
        emit("max0", SRC, &["-std=c++26", "-ftrivial-auto-var-init-max-size=0"]);
    assert_eq!(fills(body(&ir0, "big")), 2);
    let (_dir, _, ir8, _) =
        emit("max8", SRC, &["-std=c++26", "-ftrivial-auto-var-init-max-size=8"]);
    assert_eq!(fills(body(&ir8, "plain")), 2, "{ir8}");
    assert_eq!(fills(body(&ir, "plain")), 3);
}

#[test]
fn flag_values() {
    let (_dir, code, ir, err) =
        emit("pattern", SRC, &["-std=c++26", "-ftrivial-auto-var-init=pattern"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{ir}");
    let p = body(&ir, "plain");
    assert_eq!(fills(p), 3, "{p}");
    assert!(p.contains("store i32 -1431655766, ptr %1, align 4, !annotation"), "{p}");
    assert!(p.contains(" %2, i8 -86, i64 64, i1 false), !annotation"), "{p}");
    let (_dir, code, _, err) = emit("bogus", SRC, &["-ftrivial-auto-var-init=bogus"]);
    assert_eq!(code, Some(1), "{err}");
    assert!(
        err.contains("unsupported argument 'bogus' to option '-ftrivial-auto-var-init='"),
        "{err}"
    );
    let (_dir, code, _, err) = emit("badmax", SRC, &["-ftrivial-auto-var-init-max-size=x"]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("invalid integral value 'x'"), "{err}");
}

/// WP-1921 (§7y, "Redundant pre-fill under the default"): kiln's C++26
/// default leaves out the pre-fill of an aggregate whose initializer
/// writes every byte (as clang 22, with no erroneous values, fills
/// nothing; `basic.indet/ir-default-fill-elided.cpp` compares those), and
/// keeps it where a byte would otherwise be unwritten or the initializer
/// reads the variable. A written `-ftrivial-auto-var-init=zero` keeps
/// every pre-fill, as clang's does.
const AGG: &str = "void use(void *);\n\
    struct P { char c; int i; };\n\
    struct Agg { double a = 1.0; double b; };\n\
    struct Two { int a; int b; };\n\
    union U { char c; int i; };\n\
    struct NT { int a; int b; NT() : a(1) {} };\n\
    struct Gap { unsigned a : 3; unsigned : 5; unsigned char b; short s; };\n\
    struct HasP { P p; int i; };\n\
    extern \"C\" void full(double y) { Agg h{.b = y}; Two t{(int)y}; int a[4] = {(int)y}; use(&h); use(&t); use(a); }\n\
    extern \"C\" void padded(int y) { P q{.i = y}; HasP r{{1, y}, y}; P arr[2] = {{1, y}}; use(&q); use(&r); use(arr); }\n\
    extern \"C\" void unnamed_bf(unsigned y) { Gap g{y, 1, 2}; use(&g); }\n\
    extern \"C\" void kept(int y) { U u{(char)y}; NT n; Two s{y, s.a}; use(&u); use(&n); use(&s); }\n";

#[test]
fn cxx26_default_skips_redundant_prefill() {
    let (_dir, code, ir, err) = emit("agg", AGG, &["-std=c++26"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{ir}");
    for (f, n) in [("full", 0), ("padded", 3), ("unnamed_bf", 1), ("kept", 3)] {
        let b = body(&ir, f);
        assert_eq!(fills(b), n, "{f}:\n{b}");
    }
    let (_dir, code, ir, err) =
        emit("aggzero", AGG, &["-std=c++26", "-ftrivial-auto-var-init=zero"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{ir}");
    let b = body(&ir, "full");
    assert_eq!(fills(b), 3, "{b}");
}
