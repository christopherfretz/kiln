//! WP-4308: GNU `error` / `warning` end to end. kiln gives the function
//! `"dontcall-error"` / `"dontcall-warn"` as clang does, so LLVM's back
//! end fails a compile with a call that survives to code generation (or
//! warns), and a declaration that is never called, a call in `sizeof` or
//! in a discarded `if constexpr` branch is no error. Runs with each LLVM
//! it finds (`llc-19` under `-fclang-compat=19`, `llc-22`), and skips
//! without them.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

/// The LLVM configurations to compile with: kiln++ flags per LLVM found.
fn llvms() -> Vec<&'static [&'static str]> {
    let mut v: Vec<&'static [&'static str]> = Vec::new();
    if have("llc-19") {
        v.push(&["-fclang-compat=19", "--llvm-dir=/usr/lib/llvm-19"]);
    }
    if have("llc-22") {
        v.push(&["--llvm-dir=/usr/lib/llvm-22"]);
    }
    if v.is_empty() {
        eprintln!("skipping: neither llc-19 nor llc-22 found");
    }
    v
}

/// Compiles `src` with `-c`: exit code and stderr.
fn compile(d: &Path, src: &str, flags: &[&str]) -> (i32, String) {
    std::fs::write(d.join("t.cpp"), src).unwrap();
    let o = Command::new(kilnpp())
        .args(flags)
        .args(["-std=c++20", "-c", "t.cpp", "-o", "t.o"])
        .current_dir(d)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {flags:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stderr)
}

const CALLED: &str = r#"namespace acme { __attribute__((error("boom"))) int a(); }
int u() { return acme::a(); }
"#;

const WARNED: &str = r#"[[gnu::warning("careful")]] int w();
int u() { return w(); }
"#;

const UNCALLED: &str = r#"__attribute__((error("boom"))) int a();
__attribute__((error("boom"))) inline int b() { return 1; }
template <bool B> int pick() {
  if constexpr (B) return a();
  else return 0;
}
int u() { return pick<false>() + int(sizeof(a())); }
"#;

#[test]
fn a_call_that_survives_is_an_error() {
    for flags in llvms() {
        let d = scratch("dontcall-error");
        let (code, err) = compile(&d, CALLED, flags);
        assert_ne!(code, 0, "{flags:?}: the compile fails:\n{err}");
        assert!(err.contains("marked \"dontcall-error\": boom"), "{flags:?}:\n{err}");
    }
}

#[test]
fn a_warning_call_warns() {
    for flags in llvms() {
        let d = scratch("dontcall-warn");
        let (code, err) = compile(&d, WARNED, flags);
        assert_eq!(code, 0, "{flags:?}: the compile succeeds:\n{err}");
        assert!(err.contains("marked \"dontcall-warn\": careful"), "{flags:?}:\n{err}");
        assert!(d.join("t.o").exists(), "{flags:?}: an object");
    }
}

#[test]
fn no_call_no_error() {
    for flags in llvms() {
        let d = scratch("dontcall-none");
        let (code, err) = compile(&d, UNCALLED, flags);
        assert_eq!((code, err.as_str()), (0, ""), "{flags:?}");
    }
}

/// The template is empty but a constraint can still fail in the back end.
/// LLVM prints the source cookie as a line number.
#[test]
fn empty_asm_with_an_invalid_input_reports_its_place() {
    let src = r#"void f(int x) { __asm__ volatile ("" : : "i"(x) : "memory"); }"#;
    let place = src.find('"').unwrap() + 2;
    for flags in llvms() {
        let d = scratch("asm-constraint");
        let (code, err) = compile(&d, src, flags);
        assert_ne!(code, 0);
        assert!(err.contains(&format!("constraint 'i' at line {place}")), "{flags:?}: {err}");
    }
}

#[test]
fn an_invalid_asm_instruction_reports_its_place() {
    let src = r#"void f() { __asm__ volatile ("bogus_insn" : : : "memory"); }"#;
    let place = src.find('"').unwrap() + 2;
    for flags in llvms() {
        let d = scratch("asm-instruction");
        let (code, err) = compile(&d, src, flags);
        assert_ne!(code, 0, "{flags:?}: {err}");
        assert!(err.contains(&format!("!srcloc = {place}")), "{flags:?}: {err}");
    }
}
