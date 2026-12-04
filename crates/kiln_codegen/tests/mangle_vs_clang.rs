//! The Itanium mangling differential (spec/abi.md §"Mangling").
//!
//! Every `tests/mangle/*.cpp` is compiled by `clang++-19 -S -emit-llvm
//! -O0 -std=c++26 -fno-exceptions --target=<triple>` for each triple in [`TRIPLES`]; each
//! `_Z` symbol clang's IR names (definitions, declarations and
//! references, except the vtable/RTTI/thunk names WP-080 owns) must be
//! among the names kiln's mangler produces for the declarations of the
//! same file (every function in each constructor/destructor variant,
//! every variable, its guard and static-local form). The test fails
//! below [`MIN_SYMBOLS`] checked symbols per triple. Without `clang++-19`
//! it is skipped, unless `KILN_REQUIRE_LLVM=1` (GitHub CI), which makes a
//! missing `clang++-19` a failure.
//!
//! `cargo xtask ci` runs it as its own step,
//! `cargo test -p kiln_codegen --test mangle_vs_clang -- --nocapture`, so
//! the per-triple counts reach the log; `cargo xtask test tests/mangle` runs
//! it too (WP-1034, spec/harness.md "The mangling differential").
//!
//! `KILN_MANGLE_DUMP=1` prints kiln's names for each file.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use kiln_abi::mangle::{self, Structor};
use kiln_abi::{Arch, Target};
use kiln_ast::decl::DeclKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const TRIPLES: &[(&str, Arch)] =
    &[("aarch64-unknown-linux-gnu", Arch::AArch64), ("x86_64-unknown-linux-gnu", Arch::X86_64)];

/// The minimum number of distinct clang symbols checked per triple.
const MIN_SYMBOLS: usize = 800;

/// Name prefixes outside this differential: vtables, VTTs, RTTI,
/// construction vtables and thunks (WP-080).
const EXCLUDED: &[&str] = &["_ZTV", "_ZTT", "_ZTI", "_ZTS", "_ZTC", "_ZTh", "_ZTv", "_ZTc"];

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/mangle")
}

/// Kiln's names for every function and variable declared in `src`.
fn kiln_names(src: &str, arch: Arch) -> Result<BTreeSet<String>, String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target,
        &ParseOptions::default(),
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if !errors.is_empty() {
        return Err(format!("parse errors: {errors:?}"));
    }
    let ast = &tu.ast;
    let mut names = BTreeSet::new();
    // The oracle is clang 19 (member-like friend templates differ; WP-1146).
    let anon = &mut mangle::AnonIds::new().with_clang_compat(19);
    // A module interface unit's initializer (`_ZGI`).
    if let Some(u) = ast.modules.units.first()
        && u.kind.is_interface()
        && let Some(m) = &u.module
    {
        names.insert(mangle::mangle_module_initializer(ast, m, u.partition.as_deref()));
    }
    for d in ast.decls.ids() {
        match ast.decls.get(d).kind() {
            DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion => {
                names.insert(mangle::mangle_decl(ast, anon, d));
            }
            DeclKind::CXXConstructor => {
                names.insert(mangle::mangle_structor(ast, anon, d, Structor::Complete));
                names.insert(mangle::mangle_structor(ast, anon, d, Structor::Base));
            }
            DeclKind::CXXDestructor => {
                names.insert(mangle::mangle_structor(ast, anon, d, Structor::Complete));
                names.insert(mangle::mangle_structor(ast, anon, d, Structor::Base));
                names.insert(mangle::mangle_structor(ast, anon, d, Structor::Deleting));
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                for i in 0..3 {
                    names.insert(mangle::mangle_static_local(ast, anon, d, i));
                    names.insert(mangle::mangle_guard(ast, anon, d, i));
                    for t in 0..3 {
                        names.insert(mangle::mangle_ref_temporary(ast, anon, d, i, t));
                    }
                }
            }
            DeclKind::TemplateParamObject => {
                names.insert(mangle::mangle_param_object(ast, anon, d));
            }
            _ => {}
        }
    }
    Ok(names)
}

fn extract_z_symbols(ir: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (i, _) in ir.match_indices("@_Z") {
        let rest = &ir[i + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if !EXCLUDED.iter().any(|p| name.starts_with(p)) {
            names.insert(name.to_owned());
        }
    }
    names
}

/// The `_Z` symbols clang's IR for `file` names.
fn clang_names(file: &Path, triple: &str) -> Option<Result<BTreeSet<String>, String>> {
    let out = Command::new("clang++-19")
        .args(["-S", "-emit-llvm", "-O0", "-std=c++26", "-fno-exceptions"])
        .args([&format!("--target={triple}"), "-o", "-"])
        .arg(file)
        .output()
        .ok()?;
    if !out.status.success() {
        return Some(Err(String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    Some(Ok(extract_z_symbols(&String::from_utf8_lossy(&out.stdout))))
}

/// The `_Z` symbols `compiler`'s IR for in-memory C++ `src` names; `None`
/// when `compiler` is not installed.
fn clang_names_src(
    compiler: &str,
    src: &str,
    triple: &str,
) -> Option<Result<BTreeSet<String>, String>> {
    use std::io::Write;
    let mut child = Command::new(compiler)
        .args(["-x", "c++", "-S", "-emit-llvm", "-O0", "-std=c++26", "-fno-exceptions"])
        .args([&format!("--target={triple}"), "-o", "-", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(src.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return Some(Err(String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    Some(Ok(extract_z_symbols(&String::from_utf8_lossy(&out.stdout))))
}

#[test]
fn mangling_matches_clang() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus_dir())
        .expect("tests/mangle")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = Vec::new();
    for &(triple, arch) in TRIPLES {
        let mut checked = 0usize;
        for f in &files {
            let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(c) = clang_names(f, triple) else {
                assert!(
                    std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
                    "clang++-19 not found and KILN_REQUIRE_LLVM=1"
                );
                eprintln!("clang++-19 not found; skipping the mangling differential");
                return;
            };
            let theirs = match c {
                Ok(n) => n,
                Err(e) => {
                    failures.push(format!("{stem} [{triple}]: clang++-19 failed: {e}"));
                    continue;
                }
            };
            let src = std::fs::read_to_string(f).expect("read case");
            let ours = match kiln_names(&src, arch) {
                Ok(n) => n,
                Err(e) => {
                    failures.push(format!("{stem} [{triple}]: {e}"));
                    continue;
                }
            };
            if std::env::var("KILN_MANGLE_DUMP").is_ok() {
                eprintln!("==== {stem} [{triple}] kiln ====");
                for n in &ours {
                    eprintln!("{n}");
                }
            }
            for n in &theirs {
                if !ours.contains(n) {
                    failures.push(format!("{stem} [{triple}]: kiln does not produce {n}"));
                }
            }
            checked += theirs.len();
        }
        eprintln!(
            "mangle_vs_clang [{triple}]: {} files, {checked} clang symbols checked",
            files.len()
        );
        if checked < MIN_SYMBOLS {
            failures.push(format!("{triple}: only {checked} symbols (< {MIN_SYMBOLS})"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mangling mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Each name of `names`, one per line, through demangler `tool`; `None`
/// when the tool cannot be run.
fn demangle_with(tool: &str, names: &BTreeSet<String>) -> Option<Vec<String>> {
    use std::io::Write;
    let mut child = Command::new(tool)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut input = String::new();
    for n in names {
        input.push_str(n);
        input.push('\n');
    }
    child.stdin.take()?.write_all(input.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).lines().map(str::to_owned).collect())
}

/// The demangling round trip (spec/abi.md §8.15, WP-1736): every
/// `// demangles: <text>` line of a `tests/mangle/*.cpp` file is what
/// llvm-cxxfilt or GNU c++filt prints for one of kiln's names for that
/// file. Skipped, with a note, when neither demangler is installed.
#[test]
fn kiln_names_demangle() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus_dir())
        .expect("tests/mangle")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let llvm = ["llvm-cxxfilt-22", "llvm-cxxfilt-19", "llvm-cxxfilt"];
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for f in &files {
        let src = std::fs::read_to_string(f).expect("read case");
        let want: Vec<&str> =
            src.lines().filter_map(|l| l.strip_prefix("// demangles: ")).map(str::trim).collect();
        if want.is_empty() {
            continue;
        }
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ours = match kiln_names(&src, Arch::AArch64) {
            Ok(n) => n,
            Err(e) => {
                failures.push(format!("{stem}: {e}"));
                continue;
            }
        };
        let mut got: BTreeSet<String> = BTreeSet::new();
        let mut any = false;
        // The first LLVM demangler found, then GNU's.
        let first_llvm = llvm.iter().find_map(|t| demangle_with(t, &ours));
        for lines in [first_llvm, demangle_with("c++filt", &ours)].into_iter().flatten() {
            any = true;
            got.extend(lines);
        }
        if !any {
            eprintln!("no llvm-cxxfilt or c++filt found; skipping the demangling round trip");
            return;
        }
        for w in want {
            checked += 1;
            if !got.contains(w) {
                failures.push(format!("{stem}: no kiln name demangles to `{w}`"));
            }
        }
    }
    eprintln!("kiln_names_demangle: {checked} demangled names checked");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// WP-3926: mangling a generic (or templated) lambda whose trailing
/// requires-clause names its own init-capture(s) must terminate with a valid
/// Itanium encoding (`dtdefpT <name>`) rather than recursing forever through
/// `operator()`'s requires-clause. (Clang 19 and 22 SIGSEGV on this, so it
/// is verified directly and via demangler round-trip here.)
#[test]
fn lambda_own_init_capture_requires_clause_mangles() {
    let src = r"
template <class T>
int generic_in_template(T v) {
    auto lam = [x = v, y = 1](auto t) requires requires { x + y + t; } { return x + y + t; };
    return lam(2);
}
template <class T>
int nongeneric_in_template(T v) {
    auto lam = [x = v](int a) requires requires { x + a; } { return x + a; };
    return lam(3);
}
int nested_generic() {
    auto outer = [x = 10](auto a) requires requires { x + a; } {
        auto inner = [y = x + a, &x](auto b) requires requires { y + x + b; } {
            return y + x + b;
        };
        return inner(2);
    };
    return outer(20);
}
int call_all() {
    return generic_in_template(1) + nongeneric_in_template(2) + nested_generic();
}
";
    let names = kiln_names(src, Arch::AArch64).expect("parse and mangle");
    assert!(
        names.contains(
            "_ZZ19generic_in_templateIiEiT_ENKUlS0_E_clIiEEDaS0_QrqXplpldtdefpT1xdtdefpT1yfp_E"
        ),
        "missing generic_in_template lambda mangling in {names:#?}"
    );
    assert!(
        names.contains("_ZZ22nongeneric_in_templateIiEiT_ENKUliE_clEiQrqXpldtdefpT1xfp_E"),
        "missing nongeneric_in_template lambda mangling in {names:#?}"
    );
    assert!(
        names.iter().any(|n| n.contains("nested_generic")
            && n.contains("dtdefpT1y")
            && n.contains("dtdefpT1x")),
        "missing nested_generic lambda mangling in {names:#?}"
    );
    for tool in ["llvm-cxxfilt-22", "llvm-cxxfilt-19", "llvm-cxxfilt"] {
        if let Some(demangled) = demangle_with(tool, &names) {
            assert!(
                demangled.iter().any(|d| d.contains("generic_in_template<int>")
                    && d.contains("requires requires { (*this).x + (*this).y + fp; }")),
                "unexpected demangled names from {tool}: {demangled:#?}"
            );
            assert!(
                demangled.iter().any(|d| d.contains("nongeneric_in_template<int>")
                    && d.contains("requires requires { (*this).x + fp; }")),
                "unexpected demangled names from {tool}: {demangled:#?}"
            );
            break;
        }
    }
}

/// WP-4292 (spec/abi.md §8.15): two-TU symbol pair for an out-of-line tag
/// definition of an entity declared in an inline namespace.
///
/// A TU seeing only the forward declaration emits/references `_Z3apiPN1L2v11CE`
/// (with `v1`), while a TU seeing the out-of-line definition `struct L::C {};`
/// emits `_Z3apiPN1L1CE` (without `v1`), matching `clang++-19` and
/// `clang++-22`.
#[test]
fn out_of_line_inline_ns_tag_two_tu_symbol_pair() {
    let fwd_tu = r"
namespace L {
inline namespace v1 {
struct C;
}
}
void api(L::C*);
void call(L::C* p) { api(p); }
";
    let def_tu = r"
namespace L {
inline namespace v1 {
struct C;
}
}
struct L::C {};
void api(L::C*) {}
";
    for &(triple, arch) in TRIPLES {
        let fwd_kiln = kiln_names(fwd_tu, arch).expect("parse and mangle fwd_tu");
        assert!(
            fwd_kiln.contains("_Z3apiPN1L2v11CE"),
            "fwd_tu [{triple}]: kiln expected _Z3apiPN1L2v11CE, got {fwd_kiln:#?}"
        );
        assert!(
            !fwd_kiln.contains("_Z3apiPN1L1CE"),
            "fwd_tu [{triple}]: kiln unexpectedly emitted _Z3apiPN1L1CE in {fwd_kiln:#?}"
        );
        assert!(
            fwd_kiln.contains("_Z4callPN1L2v11CE"),
            "fwd_tu [{triple}]: kiln expected _Z4callPN1L2v11CE, got {fwd_kiln:#?}"
        );

        let def_kiln = kiln_names(def_tu, arch).expect("parse and mangle def_tu");
        assert!(
            def_kiln.contains("_Z3apiPN1L1CE"),
            "def_tu [{triple}]: kiln expected _Z3apiPN1L1CE, got {def_kiln:#?}"
        );
        assert!(
            !def_kiln.contains("_Z3apiPN1L2v11CE"),
            "def_tu [{triple}]: kiln unexpectedly emitted _Z3apiPN1L2v11CE in {def_kiln:#?}"
        );

        for compiler in ["clang++-19", "clang++-22"] {
            let Some(fwd_c) = clang_names_src(compiler, fwd_tu, triple) else {
                if compiler == "clang++-19" {
                    assert!(
                        std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
                        "clang++-19 not found and KILN_REQUIRE_LLVM=1"
                    );
                }
                eprintln!("{compiler} not found; skipping {compiler} check for [{triple}]");
                continue;
            };
            let fwd_c = fwd_c.unwrap_or_else(|e| panic!("{compiler} [{triple}] fwd_tu: {e}"));
            assert!(
                fwd_c.contains("_Z3apiPN1L2v11CE") && !fwd_c.contains("_Z3apiPN1L1CE"),
                "{compiler} [{triple}] fwd_tu: expected _Z3apiPN1L2v11CE only, got {fwd_c:#?}"
            );

            let def_c = clang_names_src(compiler, def_tu, triple)
                .expect("compiler available")
                .unwrap_or_else(|e| panic!("{compiler} [{triple}] def_tu: {e}"));
            assert!(
                def_c.contains("_Z3apiPN1L1CE") && !def_c.contains("_Z3apiPN1L2v11CE"),
                "{compiler} [{triple}] def_tu: expected _Z3apiPN1L1CE only, got {def_c:#?}"
            );
        }
    }
}

/// WP-4292 (spec/abi.md §8.15): intentional in-TU before-the-definition
/// difference from clang.
///
/// When `void before_def(L::C*) {}` is defined before `struct L::C {};` in the
/// same TU, clang mangles at first emission or use and emits
/// `_Z10before_defPN1L2v11CE`, whereas kiln mangles after the whole TU is
/// parsed and emits `_Z10before_defPN1L1CE`.
#[test]
fn out_of_line_inline_ns_tag_before_def_in_tu() {
    let src = r"
namespace L {
inline namespace v1 {
struct C;
}
}
void before_def(L::C*) {}
struct L::C {};
";
    for &(triple, arch) in TRIPLES {
        let ours = kiln_names(src, arch).expect("parse and mangle before_def");
        assert!(
            ours.contains("_Z10before_defPN1L1CE"),
            "[{triple}]: kiln expected _Z10before_defPN1L1CE, got {ours:#?}"
        );
        assert!(
            !ours.contains("_Z10before_defPN1L2v11CE"),
            "[{triple}]: kiln unexpectedly emitted _Z10before_defPN1L2v11CE in {ours:#?}"
        );

        for compiler in ["clang++-19", "clang++-22"] {
            let Some(theirs) = clang_names_src(compiler, src, triple) else {
                if compiler == "clang++-19" {
                    assert!(
                        std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
                        "clang++-19 not found and KILN_REQUIRE_LLVM=1"
                    );
                }
                eprintln!("{compiler} not found; skipping {compiler} check for [{triple}]");
                continue;
            };
            let theirs = theirs.unwrap_or_else(|e| panic!("{compiler} [{triple}] before_def: {e}"));
            assert!(
                theirs.contains("_Z10before_defPN1L2v11CE")
                    && !theirs.contains("_Z10before_defPN1L1CE"),
                "{compiler} [{triple}] before_def: expected _Z10before_defPN1L2v11CE only, got {theirs:#?}"
            );
        }
    }
}
