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
    kiln_names_with_opts(src, arch, &ParseOptions::default(), 19)
}

fn kiln_names_with_opts(
    src: &str,
    arch: Arch,
    opts: &ParseOptions,
    mangle_compat: u32,
) -> Result<BTreeSet<String>, String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if !errors.is_empty() {
        return Err(format!("parse errors: {errors:?}"));
    }
    let ast = &tu.ast;
    let mut names = BTreeSet::new();
    let anon = &mut mangle::AnonIds::new().with_clang_compat(mangle_compat);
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
    let ir = String::from_utf8_lossy(&out.stdout);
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
    Some(Ok(names))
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

/// WP-4238:
/// (a) Dependent and instantiation-dependent `noexcept(expr)` on function types
///     mangles as `DO <expr> E` in every standard mode (C++11/14/17/20), while
///     non-dependent `noexcept`/`noexcept(true)` emits `Do` only in C++17+.
/// (b) `za(first<void(S::*)(), typename T::X>, void(S::*)())` and related
///     instantiation-dependent alias-template substitution shapes match clang 22
///     under `-fclang-compat=22` and clang 19 under `-fclang-compat=19`.
#[test]
fn wp4238_noexcept_pre_cxx17_and_alias_subst_compat() {
    use kiln_lex::Std;

    let src_noexcept = r"
struct S {};
template <class U> struct Box {};
template <int N> void a(void (*)() noexcept(N)) {}
template <int N> void a_ref(void (&)() noexcept(N)) {}
template <int N> void a_mem(void (S::*)() noexcept(N)) {}
template <int N> void a_same(void (*)() noexcept(N), void (*)() noexcept(N)) {}
template <int N> void a_nd(void (*)() noexcept(true)) {}
template <int N> void a_box(Box<void() noexcept(N)>, Box<void()>) {}
void use() {
    void (*p)() noexcept = nullptr;
    a<1>(nullptr);
    a_ref<1>(*p);
    a_mem<1>(nullptr);
    a_same<1>(nullptr, nullptr);
    a_nd<1>(nullptr);
    a_box<1>({}, {});
}
";
    for std in [Std::Cxx11, Std::Cxx14] {
        let opts = ParseOptions { std, ..ParseOptions::default() };
        let names = kiln_names_with_opts(src_noexcept, Arch::AArch64, &opts, 22).expect("mangle");
        assert!(names.contains("_Z1aILi1EEvPDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_refILi1EEvRDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_memILi1EEvM1SDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z6a_sameILi1EEvPDOT_EFvvEPDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z4a_ndILi1EEvPFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_boxILi1EEv3BoxIDOT_EFvvEES2_"), "{std:?}: {names:#?}");
    }
    for std in [Std::Cxx17, Std::Cxx20] {
        let opts = ParseOptions { std, ..ParseOptions::default() };
        let names = kiln_names_with_opts(src_noexcept, Arch::AArch64, &opts, 22).expect("mangle");
        assert!(names.contains("_Z1aILi1EEvPDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_refILi1EEvRDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_memILi1EEvM1SDOT_EFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z6a_sameILi1EEvPDOT_EFvvES1_"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z4a_ndILi1EEvPDoFvvE"), "{std:?}: {names:#?}");
        assert!(names.contains("_Z5a_boxILi1EEv3BoxIDOT_EFvvEES0_IFvvEE"), "{std:?}: {names:#?}");
    }

    let src_alias = r"
struct S {};
struct HasX { using X = int; };
template <typename A, typename B> using first = A;
template <typename B> using always_mptr = void (S::*)();
template <typename T> void za(first<void(S::*)(), typename T::X>, void(S::*)()) {}
template <typename T> void za_fn(first<void(*)(), typename T::X>, void(*)()) {}
template <typename T> void za_sp(first<S*, typename T::X>, S*) {}
template <typename T> void za_md(first<int S::*, typename T::X>, int S::*) {}
template <typename T> void za_fsub(first<void(S::*)(), typename T::X>, void(*)()) {}
template <typename T> void za_body(always_mptr<typename T::X>, void(S::*)()) {}
void use() {
    za<HasX>(nullptr, nullptr);
    za_fn<HasX>(nullptr, nullptr);
    za_sp<HasX>(nullptr, nullptr);
    za_md<HasX>(nullptr, nullptr);
    za_fsub<HasX>(nullptr, nullptr);
    za_body<HasX>(nullptr, nullptr);
}
";
    let opts22 = ParseOptions { clang_compat: 22, ..ParseOptions::default() };
    let n22 = kiln_names_with_opts(src_alias, Arch::AArch64, &opts22, 22).expect("mangle 22");
    assert!(n22.contains("_Z2zaI4HasXEvM1SFvvEMS1_FvvE"), "compat 22: {n22:#?}");
    assert!(n22.contains("_Z5za_fnI4HasXEvPFvvEPS1_"), "compat 22: {n22:#?}");
    assert!(n22.contains("_Z5za_spI4HasXEvP1SPS1_"), "compat 22: {n22:#?}");
    assert!(n22.contains("_Z5za_mdI4HasXEvM1SiMS1_i"), "compat 22: {n22:#?}");
    assert!(n22.contains("_Z7za_fsubI4HasXEvM1SFvvEPS2_"), "compat 22: {n22:#?}");
    assert!(n22.contains("_Z7za_bodyI4HasXEvM1SFvvEMS1_FvvE"), "compat 22: {n22:#?}");

    let opts19 = ParseOptions { clang_compat: 19, ..ParseOptions::default() };
    let n19 = kiln_names_with_opts(src_alias, Arch::AArch64, &opts19, 19).expect("mangle 19");
    assert!(n19.contains("_Z2zaI4HasXEvM1SFvvES3_"), "compat 19: {n19:#?}");
    assert!(n19.contains("_Z5za_fnI4HasXEvPFvvES2_"), "compat 19: {n19:#?}");
    assert!(n19.contains("_Z5za_spI4HasXEvP1SS2_"), "compat 19: {n19:#?}");
    assert!(n19.contains("_Z5za_mdI4HasXEvM1SiS2_"), "compat 19: {n19:#?}");
    assert!(n19.contains("_Z7za_fsubI4HasXEvM1SFvvEPFvvE"), "compat 19: {n19:#?}");
    assert!(n19.contains("_Z7za_bodyI4HasXEvM1SFvvEMS1_FvvE"), "compat 19: {n19:#?}");
}
