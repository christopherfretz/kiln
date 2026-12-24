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
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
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
    kiln_names_compat(src, arch, 19)
}

fn kiln_names_compat(src: &str, arch: Arch, compat: u32) -> Result<BTreeSet<String>, String> {
    let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
    kiln_names_with_opts(src, arch, &opts, compat)
}

fn kiln_names_with_opts(
    src: &str,
    arch: Arch,
    opts: &ParseOptions,
    mangle_compat: u32,
) -> Result<BTreeSet<String>, String> {
    let target = Target::for_arch(arch);
    let tu = parse_case(src, &target, opts)?;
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
                if ast
                    .decls
                    .var(d)
                    .is_some_and(|v| v.spec.tls() == kiln_ast::decl::TlsKind::Dynamic)
                {
                    names.insert(mangle::mangle_thread_local(ast, anon, d, "_ZTW"));
                    names.insert(mangle::mangle_thread_local(ast, anon, d, "_ZTH"));
                }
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

fn parse_case(src: &str, target: &Target, opts: &ParseOptions) -> Result<ParsedTu, String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), opts, ConstexprLimits::default());
    let errors: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if !errors.is_empty() {
        return Err(format!("parse errors: {errors:?}"));
    }
    Ok(tu)
}

fn kiln_emitted_names(src: &str, arch: Arch, compat: u32) -> Result<BTreeSet<String>, String> {
    let target = Target::for_arch(arch);
    let opts = ParseOptions { clang_compat: compat, exceptions: false, ..ParseOptions::default() };
    let mut tu = parse_case(src, &target, &opts)?;
    let opts =
        CodegenOptions { clang_compat: compat, exceptions: false, ..CodegenOptions::default() };
    let module = emit(&mut tu.ast, &mut tu.oven, &target, &opts).map_err(|e| e.to_string())?;
    Ok(extract_z_symbols(&module.to_string()))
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
    clang_names_with("clang++-19", file, triple)
}

fn clang_names_with(
    tool: &str,
    file: &Path,
    triple: &str,
) -> Option<Result<BTreeSet<String>, String>> {
    let out = Command::new(tool)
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

/// WP-4238:
/// (a) Dependent and instantiation-dependent `noexcept(expr)` on function types
///     mangles as `DO <expr> E` in every standard mode (C++11/14/17/20), while
///     non-dependent `noexcept`/`noexcept(true)` emits `Do` only in C++17+.
/// (b) `za(first<void(S::*)(), typename T::X>, void(S::*)())` and related
///     instantiation-dependent alias-template substitution shapes match clang 22
///     under `-fclang-compat=22` and clang 19 under `-fclang-compat=19`.
#[test]
fn wp4238_noexcept_pre_cxx17_compat() {
    use kiln_lex::Std;

    let src_noexcept = r"
struct S {};
struct A { static constexpr bool v = true; using X = int; };
template <class U> struct Box {};
template <class T, class U = int> using first = T;
template <class T, class U> using outer = first<T, U>;
template <class T, class U = void (*)() noexcept(T::v)> using def_exc = U;
template <int N> void a(void (*)() noexcept(N)) {}
template <int N> void a_ref(void (&)() noexcept(N)) {}
template <int N> void a_mem(void (S::*)() noexcept(N)) {}
template <int N> void a_same(void (*)() noexcept(N), void (*)() noexcept(N)) {}
template <int N> void a_nd(void (*)() noexcept(true)) {}
template <int N> void a_box(Box<void() noexcept(N)>, Box<void()>) {}
template <class T> void n6(first<void (*)() noexcept(T::v), int>, void (*)()) {}
template <class T> void n6_nested(outer<void (*)() noexcept(T::v), int>, void (*)()) {}
template <class T> void n6_def(def_exc<T>, void (*)()) {}
template <class T> void n6_nd(first<void (*)() noexcept, typename T::X>, void (*)()) {}
template <class T> void n6_same(first<void (*)() noexcept(T::v), int>, void (*)() noexcept(T::v)) {}
void use() {
    void (*p)() noexcept = nullptr;
    a<1>(nullptr);
    a_ref<1>(*p);
    a_mem<1>(nullptr);
    a_same<1>(nullptr, nullptr);
    a_nd<1>(nullptr);
    a_box<1>({}, {});
    n6<A>(nullptr, nullptr);
    n6_nested<A>(nullptr, nullptr);
    n6_def<A>(nullptr, nullptr);
    n6_nd<A>(nullptr, nullptr);
    n6_same<A>(nullptr, nullptr);
}
";
    for std in [Std::Cxx11, Std::Cxx14] {
        let opts22 = ParseOptions { std, clang_compat: 22, ..ParseOptions::default() };
        let names = kiln_names_with_opts(src_noexcept, Arch::AArch64, &opts22, 22).expect("mangle");
        for sym in [
            "_Z1aILi1EEvPDOT_EFvvE",
            "_Z5a_refILi1EEvRDOT_EFvvE",
            "_Z5a_memILi1EEvM1SDOT_EFvvE",
            "_Z6a_sameILi1EEvPDOT_EFvvEPDOT_EFvvE",
            "_Z4a_ndILi1EEvPFvvE",
            "_Z5a_boxILi1EEv3BoxIDOT_EFvvEES2_",
            "_Z2n6I1AEvPDOsrT_1vEFvvEPFvvE",
            "_Z9n6_nestedI1AEvPDOsrT_1vEFvvEPFvvE",
            "_Z6n6_defI1AEvPDOsrT_1vEFvvEPFvvE",
            "_Z5n6_ndI1AEvPFvvEPS1_",
            "_Z7n6_sameI1AEvPDOsrT_1vEFvvEPDOsrS1_1vEFvvE",
        ] {
            assert!(names.contains(sym), "{std:?} c22 missing {sym}: {names:#?}");
        }

        let opts19 = ParseOptions { std, clang_compat: 19, ..ParseOptions::default() };
        let n19 = kiln_names_with_opts(src_noexcept, Arch::AArch64, &opts19, 19).expect("mangle19");
        for sym in [
            "_Z1aILi1EEvPDOT_EFvvE",
            "_Z5a_boxILi1EEv3BoxIDOT_EFvvEES2_",
            "_Z2n6I1AEvPFvvES2_",
            "_Z9n6_nestedI1AEvPFvvES2_",
            "_Z6n6_defI1AEvPFvvES2_",
            "_Z5n6_ndI1AEvPFvvES2_",
            "_Z7n6_sameI1AEvPFvvEPDOsrT_1vEFvvE",
        ] {
            assert!(n19.contains(sym), "{std:?} c19 missing {sym}: {n19:#?}");
        }
    }
    for std in [Std::Cxx17, Std::Cxx20] {
        for compat in [22u32, 19] {
            let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
            let names =
                kiln_names_with_opts(src_noexcept, Arch::AArch64, &opts, compat).expect("mangle");
            for sym in [
                "_Z1aILi1EEvPDOT_EFvvE",
                "_Z5a_refILi1EEvRDOT_EFvvE",
                "_Z5a_memILi1EEvM1SDOT_EFvvE",
                "_Z6a_sameILi1EEvPDOT_EFvvES1_",
                "_Z4a_ndILi1EEvPDoFvvE",
                "_Z5a_boxILi1EEv3BoxIDOT_EFvvEES0_IFvvEE",
                "_Z2n6I1AEvPDOsrT_1vEFvvEPFvvE",
                "_Z9n6_nestedI1AEvPDOsrT_1vEFvvEPFvvE",
                "_Z6n6_defI1AEvPDOsrT_1vEFvvEPFvvE",
                "_Z5n6_ndI1AEvPDoFvvEPFvvE",
                "_Z7n6_sameI1AEvPDOsrT_1vEFvvES3_",
            ] {
                assert!(names.contains(sym), "{std:?} c{compat} missing {sym}: {names:#?}");
            }
        }
    }
}

/// WP-4238: Pre-C++17 redeclared function templates with differing parameter /
/// return exception specs instantiate and mangle the most recent visible
/// declaration at the point of specialization (and accept `k1<A>(&h)` /
/// `k6<A>(&h)`).
#[test]
fn wp4238_redeclared_pre_cxx17_noexcept_compat() {
    use kiln_lex::Std;

    let src_redecl = r"
struct A { static constexpr bool v = true; };
void g() noexcept {}
void h() {}

template<class T> void k1(void(*)() noexcept(T::v));
template<class T> void k1(void(*)()) {}

template<class T> void k2(void(*)());
template<class T> void k2(void(*)() noexcept(T::v)) {}

template<class T> void k3(void(*)() noexcept(T::v));
template<class T> void k3(void(*)());
template<class T> void k3(void(*)() noexcept(T::v)) {}

template<class T> void k4(void(*)() noexcept(T::v));
void use_k4_mid() { k4<A>(&g); }
template<class T> void k4(void(*)()) {}

template<class T> void k6(void(*)() noexcept(T::v)) {}
template<class T> void k6(void(*)());

template<class T> void k7(void(*)()) {}
template<class T> void k7(void(*)() noexcept(T::v));

template<class T> auto r1() -> void(*)() noexcept(T::v);
template<class T> auto r1() -> void(*)() { return nullptr; }

template<class T> auto r2() -> void(*)();
template<class T> auto r2() -> void(*)() noexcept(T::v) { return nullptr; }

void use() {
    k1<A>(&g);
    k1<A>(&h);
    k2<A>(&g);
    k3<A>(&g);
    k4<A>(&g);
    k6<A>(&g);
    k6<A>(&h);
    k7<A>(&g);
    (void)r1<A>();
    (void)r2<A>();
}
";
    for std in [Std::Cxx11, Std::Cxx14] {
        for compat in [22u32, 19] {
            let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
            let names =
                kiln_names_with_opts(src_redecl, Arch::AArch64, &opts, compat).expect("redecl");
            for sym in [
                "_Z2k1I1AEvPFvvE",
                "_Z2k2I1AEvPDOsrT_1vEFvvE",
                "_Z2k3I1AEvPDOsrT_1vEFvvE",
                "_Z2k4I1AEvPDOsrT_1vEFvvE",
                "_Z2k6I1AEvPFvvE",
                "_Z2k7I1AEvPDOsrT_1vEFvvE",
                "_Z2r1I1AEPFvvEv",
                "_Z2r2I1AEPDOsrT_1vEFvvEv",
            ] {
                assert!(names.contains(sym), "{std:?} c{compat} missing {sym}: {names:#?}");
            }
        }
    }
}

/// WP-4238: Instantiation-dependent non-dependent alias-template substitution
/// shapes (`za`, `ze` written class-template defaults, redeclared alias sugar)
/// match clang 22 under `-fclang-compat=22` and clang 19 under
/// `-fclang-compat=19`.
#[test]
fn wp4238_alias_subst_compat() {
    let src_alias = r"
struct S {};
struct HasX { using X = int; };
template <typename A, typename B = int> struct Two {};
template <typename A, typename B = int, typename C = double> struct Three {};
namespace Ns { template <typename A, typename B = int> struct Two {}; }
template <typename A, typename B> using first = A;
template <typename A, typename B> using outer = first<A, B>;
template <typename B> using always_mptr = void (S::*)();
template <typename T> void za(first<void(S::*)(), typename T::X>, void(S::*)()) {}
template <typename T> void za_fn(first<void(*)(), typename T::X>, void(*)()) {}
template <typename T> void za_sp(first<S*, typename T::X>, S*) {}
template <typename T> void za_md(first<int S::*, typename T::X>, int S::*) {}
template <typename T> void za_fsub(first<void(S::*)(), typename T::X>, void(*)()) {}
template <typename T> void za_body(always_mptr<typename T::X>, void(S::*)()) {}
template <typename T> void ze(first<Two<char>, typename T::X>, Two<char>) {}
template <typename T> void ze_multi(first<Three<char>, typename T::X>, Three<char>) {}
template <typename T> void ze_nested(outer<Two<char>, typename T::X>, Two<char>) {}
template <typename T> void ze_ns(first<Ns::Two<char>, typename T::X>, Ns::Two<char>, Ns::Two<int>) {}
template <typename T> void z_redecl1(first<void(S::*)(), typename T::X>, void(S::*)());
template <typename T> void z_redecl1(void(S::*)(), void(S::*)()) {}
template <typename T> void z_redecl2(void(S::*)(), void(S::*)());
template <typename T> void z_redecl2(first<void(S::*)(), typename T::X>, void(S::*)()) {}
void use() {
    za<HasX>(nullptr, nullptr);
    za_fn<HasX>(nullptr, nullptr);
    za_sp<HasX>(nullptr, nullptr);
    za_md<HasX>(nullptr, nullptr);
    za_fsub<HasX>(nullptr, nullptr);
    za_body<HasX>(nullptr, nullptr);
    ze<HasX>({}, {});
    ze_multi<HasX>({}, {});
    ze_nested<HasX>({}, {});
    ze_ns<HasX>({}, {}, {});
    z_redecl1<HasX>(nullptr, nullptr);
    z_redecl2<HasX>(nullptr, nullptr);
}
";
    let opts22 = ParseOptions { clang_compat: 22, ..ParseOptions::default() };
    let n22 = kiln_names_with_opts(src_alias, Arch::AArch64, &opts22, 22).expect("mangle 22");
    for sym in [
        "_Z2zaI4HasXEvM1SFvvEMS1_FvvE",
        "_Z5za_fnI4HasXEvPFvvEPS1_",
        "_Z5za_spI4HasXEvP1SPS1_",
        "_Z5za_mdI4HasXEvM1SiMS1_i",
        "_Z7za_fsubI4HasXEvM1SFvvEPS2_",
        "_Z7za_bodyI4HasXEvM1SFvvEMS1_FvvE",
        "_Z2zeI4HasXEv3TwoIcES2_",
        "_Z8ze_multiI4HasXEv5ThreeIcES2_",
        "_Z9ze_nestedI4HasXEv3TwoIcES2_",
        "_Z5ze_nsI4HasXEvN2Ns3TwoIcEES3_NS2_IiiEE",
        "_Z9z_redecl1I4HasXEvM1SFvvES3_",
        "_Z9z_redecl2I4HasXEvM1SFvvEMS1_FvvE",
    ] {
        assert!(n22.contains(sym), "compat 22 missing {sym}: {n22:#?}");
    }

    let opts19 = ParseOptions { clang_compat: 19, ..ParseOptions::default() };
    let n19 = kiln_names_with_opts(src_alias, Arch::AArch64, &opts19, 19).expect("mangle 19");
    for sym in [
        "_Z2zaI4HasXEvM1SFvvES3_",
        "_Z5za_fnI4HasXEvPFvvES2_",
        "_Z5za_spI4HasXEvP1SS2_",
        "_Z5za_mdI4HasXEvM1SiS2_",
        "_Z7za_fsubI4HasXEvM1SFvvEPFvvE",
        "_Z7za_bodyI4HasXEvM1SFvvEMS1_FvvE",
        "_Z2zeI4HasXEv3TwoIciES2_",
        "_Z8ze_multiI4HasXEv5ThreeIcidES2_",
        "_Z9ze_nestedI4HasXEv3TwoIciES2_",
        "_Z5ze_nsI4HasXEvN2Ns3TwoIciEES3_NS2_IiiEE",
        "_Z9z_redecl1I4HasXEvM1SFvvES3_",
        "_Z9z_redecl2I4HasXEvM1SFvvES3_",
    ] {
        assert!(n19.contains(sym), "compat 19 missing {sym}: {n19:#?}");
    }
}

struct AnonWindowDecls {
    tag_l: kiln_ast::ids::DeclId,
    tag_k: kiln_ast::ids::DeclId,
    tag_p: kiln_ast::ids::DeclId,
    l_g: kiln_ast::ids::DeclId,
    take_n: kiln_ast::ids::DeclId,
    take2_lk: kiln_ast::ids::DeclId,
    vb_class: kiln_ast::ids::DeclId,
    vb_constructor: kiln_ast::ids::DeclId,
    vb_destructor: kiln_ast::ids::DeclId,
    vt_n: kiln_ast::ids::DeclId,
    tl_n: kiln_ast::ids::DeclId,
    sl_var: kiln_ast::ids::DeclId,
    p_g: kiln_ast::ids::DeclId,
}

fn find_anon_window_decls(ast: &kiln_ast::Ast) -> AnonWindowDecls {
    let (mut tag_l, mut tag_k, mut tag_p) = (None, None, None);
    for d in ast.decls.ids() {
        if ast.first(d) != d || ast.decls.get(d).kind() != DeclKind::CXXRecord {
            continue;
        }
        if ast.decls.typedef_for_anon(d).is_some()
            && !ast.decls.get(d).flags().contains(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
        {
            match mangle::decl_name(ast, d).as_str() {
                "L" => tag_l = Some(d),
                "K" => tag_k = Some(d),
                "P" => tag_p = Some(d),
                _ => {}
            }
        }
    }
    let (tag_l, tag_k, tag_p) = (
        tag_l.expect("instantiated L"),
        tag_k.expect("instantiated K"),
        tag_p.expect("instantiated P"),
    );

    let (mut l_g, mut p_g, mut take_n, mut take2_lk) = (None, None, None, None);
    let (mut vb_class, mut vb_constructor, mut vb_destructor) = (None, None, None);
    let (mut vt_n, mut tl_n, mut sl_var) = (None, None, None);

    for d in ast.decls.ids() {
        if ast.first(d) != d {
            continue;
        }
        let kind = ast.decls.get(d).kind();
        let name = mangle::decl_name(ast, d);
        let ctx = ast.decls.get(d).ctx().map(|c| ast.first(c));
        match kind {
            DeclKind::CXXMethod if name == "g" && ctx == Some(tag_l) => l_g = Some(d),
            DeclKind::CXXMethod if name == "g" && ctx == Some(tag_p) => p_g = Some(d),
            DeclKind::Function if name == "take" && ast.spec_info(d).is_some() => take_n = Some(d),
            DeclKind::Function if name == "take2" && ast.spec_info(d).is_some() => {
                take2_lk = Some(d);
            }
            DeclKind::CXXRecord if name == "VB" && ast.spec_info(d).is_some() => vb_class = Some(d),
            DeclKind::CXXConstructor
                if ctx == vb_class
                    && vb_class.is_some()
                    && ast.decls.function(d).is_some_and(|f| ast.lists.is_empty(f.params)) =>
            {
                vb_constructor = Some(d);
            }
            DeclKind::CXXDestructor if ctx == vb_class && vb_class.is_some() => {
                vb_destructor = Some(d);
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization
                if name == "vt" && ast.spec_info(d).is_some() =>
            {
                vt_n = Some(d);
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization
                if name == "tl" && ast.spec_info(d).is_some() =>
            {
                tl_n = Some(d);
            }
            DeclKind::Var if name == "sl" && ctx == take_n && take_n.is_some() => sl_var = Some(d),
            _ => {}
        }
    }

    AnonWindowDecls {
        tag_l,
        tag_k,
        tag_p,
        l_g: l_g.expect("L::g"),
        take_n: take_n.expect("take<N>"),
        take2_lk: take2_lk.expect("take2<L, K>"),
        vb_class: vb_class.expect("VB<N>"),
        vb_constructor: vb_constructor.expect("VB<N>::VB"),
        vb_destructor: vb_destructor.expect("VB<N>::~VB"),
        vt_n: vt_n.expect("vt<N>"),
        tl_n: tl_n.expect("tl<N>"),
        sl_var: sl_var.expect("take<N>::sl"),
        p_g: p_g.expect("P::g"),
    }
}

const ANON_WINDOW_SRC: &str = r"
template <class T> int take(T) {
    static int sl = 1;
    return sl;
}
template <class T, class U> int take2(T, U) { return 1; }
template <class T> struct VB {
    VB() {}
    virtual ~VB() {}
};
template <class T> const int& vt = 42;
template <class T> thread_local int tl = 7;

template <class T> int rec() {
    typedef struct {
        int g() {
            struct N {};
            VB<N> vb;
            return take(N{}) + vt<N> + tl<N>;
        }
    } L;
    typedef struct {
        int k() { return take2(L{}, *this); }
    } K;
    return L{}.g() + K{}.k();
}

namespace {
struct Priv {};
}
template <class T> int priv_rec() {
    typedef struct {
        int g() { return 1; }
    } P;
    return P{}.g();
}

int entry() { return rec<int>() + priv_rec<Priv>(); }
";

/// WP-4263 Stage 2: Sema's request graph automatically populates
/// `ast.templates.anon_window_tags` for eligible entities, suppressing the
/// typedef linkage name to `Ut_` / `Ut<n>_` (or `$_N` when internal) for
/// `mangle_decl`, `mangle_structor`, `mangle_guard`, and `mangle_ref_temporary`,
/// while keeping `1L` for vtables, RTTI, thunks, structor comdats, `_ZTW`/`_ZTH`,
/// and static locals (and their guards).
#[test]
fn anon_window_tags_suppression_plumbing() {
    use kiln_ast::RawId as _;
    let sm = SourceManager::new();
    let file =
        sm.add_virtual("wp4263_stage2.cpp", ANON_WINDOW_SRC.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::AArch64),
        &ParseOptions::default(),
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "parse errors: {errors:?}");

    // Stage 2 populates `anon_window_tags` automatically from Sema's request graph.
    assert!(!tu.ast.templates.anon_window_tags_empty());
    let d = find_anon_window_decls(&tu.ast);
    let ast = &tu.ast;
    let tags_of = |decl: kiln_ast::DeclId| -> &[u32] {
        ast.templates.anon_window_tags_of(ast.first(decl)).map_or(&[], |list| ast.lists.get(list))
    };
    for e in [d.l_g, d.take_n, d.vb_constructor, d.vb_destructor, d.vt_n, d.tl_n] {
        assert_eq!(tags_of(e), &[ast.first(d.tag_l).raw()], "expected tag L on {e:?}");
    }
    assert_eq!(tags_of(d.take2_lk), &[ast.first(d.tag_k).raw()]);
    assert_eq!(tags_of(d.p_g), &[ast.first(d.tag_p).raw()]);
    assert!(tags_of(d.sl_var).is_empty(), "static local must not be tagged");

    let mut anon = mangle::AnonIds::new();

    // Eligible entities suppressed to `Ut_` (and `Ut0_` for 2nd tag K, `$_0` for internal P).
    assert_eq!(mangle::mangle_decl(ast, &mut anon, d.l_g), "_ZZ3recIiEivENUt_1gEv");
    assert_eq!(
        mangle::mangle_decl(ast, &mut anon, d.take_n),
        "_Z4takeIZZ3recIiEivENUt_1gEvE1NEiT_"
    );
    assert_eq!(
        mangle::mangle_structor(ast, &mut anon, d.vb_constructor, Structor::Complete),
        "_ZN2VBIZZ3recIiEivENUt_1gEvE1NEC1Ev"
    );
    assert_eq!(
        mangle::mangle_structor(ast, &mut anon, d.vb_constructor, Structor::Base),
        "_ZN2VBIZZ3recIiEivENUt_1gEvE1NEC2Ev"
    );
    assert_eq!(
        mangle::mangle_structor(ast, &mut anon, d.vb_destructor, Structor::Deleting),
        "_ZN2VBIZZ3recIiEivENUt_1gEvE1NED0Ev"
    );
    assert_eq!(
        mangle::mangle_structor(ast, &mut anon, d.vb_destructor, Structor::Complete),
        "_ZN2VBIZZ3recIiEivENUt_1gEvE1NED1Ev"
    );
    assert_eq!(
        mangle::mangle_structor(ast, &mut anon, d.vb_destructor, Structor::Base),
        "_ZN2VBIZZ3recIiEivENUt_1gEvE1NED2Ev"
    );
    assert_eq!(mangle::mangle_decl(ast, &mut anon, d.vt_n), "_Z2vtIZZ3recIiEivENUt_1gEvE1NE");
    assert_eq!(mangle::mangle_guard(ast, &mut anon, d.vt_n, 0), "_ZGV2vtIZZ3recIiEivENUt_1gEvE1NE");
    assert_eq!(
        mangle::mangle_ref_temporary(ast, &mut anon, d.vt_n, 0, 0),
        "_ZGR2vtIZZ3recIiEivENUt_1gEvE1NE_"
    );
    assert_eq!(mangle::mangle_decl(ast, &mut anon, d.tl_n), "_Z2tlIZZ3recIiEivENUt_1gEvE1NE");
    assert_eq!(mangle::mangle_guard(ast, &mut anon, d.tl_n, 0), "_ZGV2tlIZZ3recIiEivENUt_1gEvE1NE");
    // Per-instance suppression: `L` closed (`1L`), `K` open (`Ut0_`, with no trailing `_0`).
    assert_eq!(
        mangle::mangle_decl(ast, &mut anon, d.take2_lk),
        "_Z5take2IZ3recIiEivE1LZS0_IiEivEUt0_EiT_T0_"
    );
    // Internal-linkage suppressed local class uses `$_0` (no trailing `_0`).
    assert_eq!(
        mangle::mangle_decl(ast, &mut anon, d.p_g),
        "_ZZ8priv_recIN12_GLOBAL__N_14PrivEEivEN3$_01gEv"
    );

    // Non-tagged / late-named symbols MUST still use `1L`.
    assert_non_suppressed_symbols(ast, &mut anon, &d);
}

fn assert_non_suppressed_symbols(
    ast: &kiln_ast::Ast,
    anon: &mut mangle::AnonIds,
    d: &AnonWindowDecls,
) {
    assert_eq!(
        mangle::mangle_class_special(ast, anon, "_ZTV", d.vb_class),
        "_ZTV2VBIZZ3recIiEivEN1L1gEvE1NE"
    );
    assert_eq!(
        mangle::mangle_class_special(ast, anon, "_ZTI", d.vb_class),
        "_ZTI2VBIZZ3recIiEivEN1L1gEvE1NE"
    );
    assert_eq!(
        mangle::mangle_class_special(ast, anon, "_ZTS", d.vb_class),
        "_ZTS2VBIZZ3recIiEivEN1L1gEvE1NE"
    );
    let vb_ty = ast.decls.get(d.vb_class).ty().expect("VB<N> type");
    assert_eq!(mangle::mangle_rtti(ast, anon, vb_ty, "_ZTI"), "_ZTI2VBIZZ3recIiEivEN1L1gEvE1NE");
    assert_eq!(
        mangle::mangle_structor_comdat(ast, anon, d.vb_constructor),
        "_ZN2VBIZZ3recIiEivEN1L1gEvE1NEC5Ev"
    );
    assert_eq!(
        mangle::mangle_thunk(ast, anon, d.vb_destructor, Structor::Complete, (-8, 0), (0, 0)),
        "_ZThn8_N2VBIZZ3recIiEivEN1L1gEvE1NED1Ev"
    );
    assert_eq!(
        mangle::mangle_thread_local(ast, anon, d.tl_n, "_ZTW"),
        "_ZTW2tlIZZ3recIiEivEN1L1gEvE1NE"
    );
    assert_eq!(
        mangle::mangle_thread_local(ast, anon, d.tl_n, "_ZTH"),
        "_ZTH2tlIZZ3recIiEivEN1L1gEvE1NE"
    );
    assert_eq!(
        mangle::mangle_static_local(ast, anon, d.sl_var, 0),
        "_ZZ4takeIZZ3recIiEivEN1L1gEvE1NEiT_E2sl"
    );
    assert_eq!(
        mangle::mangle_guard(ast, anon, d.sl_var, 0),
        "_ZGVZ4takeIZZ3recIiEivEN1L1gEvE1NEiT_E2sl"
    );
}

/// WP-4263 Stage 2 (sub-mangler guard): nested partial manglers (`sub_mangler`)
/// inside `Mangler` — `KilnHashed` reflection literals (`reflect.rs`) and
/// `template_head_differs` (`constraint.rs`) — must inherit `self.suppressed`
/// rather than dropping it via a fresh unsuppressed `Mangler`.
#[test]
fn anon_window_sub_mangler_preserves_suppressed() {
    // 1. `KilnHashed` reflection literal inside a `Ut_`-suppressed specialization.
    let refl_src = r"
namespace std::meta { using info = decltype(^^int); }
template <std::meta::info R> int rtake() { return 1; }
template <class T> int rrec() {
    typedef struct {
        int g() {
            struct N {};
            return rtake<^^N>();
        }
    } L;
    return L{}.g();
}
int entry() { return rrec<int>(); }
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("wp4263_sub_refl.cpp", refl_src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::AArch64),
        &opts,
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "reflection parse errors: {errors:?}");

    let rtake_spec = tu
        .ast
        .decls
        .ids()
        .find(|&d| {
            let n = tu.ast.decls.get(d);
            n.kind() == DeclKind::Function
                && tu.ast.first(d) == d
                && tu.ast.spec_info(d).is_some()
                && mangle::decl_name(&tu.ast, d) == "rtake"
        })
        .expect("rtake<^^N>");

    // With `suppressed` active: both GCC structural mode and KilnHashed mode
    // must reflect `Ut_` (not `1L`).
    let mut anon_gcc = mangle::AnonIds::with_reflection_mangling(mangle::ReflectionMangling::Gcc);
    let gcc_suppressed = mangle::mangle_decl(&tu.ast, &mut anon_gcc, rtake_spec);
    assert!(
        gcc_suppressed.contains("Ut_"),
        "expected Ut_ in GCC reflection mangling, got {gcc_suppressed}"
    );
    let mut anon_hash =
        mangle::AnonIds::with_reflection_mangling(mangle::ReflectionMangling::KilnHashed);
    let hashed_suppressed = mangle::mangle_decl(&tu.ast, &mut anon_hash, rtake_spec);

    // Clear `anon_window_tags` on `rtake_spec` and verify KilnHashed changes
    // (proving `sub_mangler` actually honored `self.suppressed` when hashing).
    tu.ast.templates.set_anon_window_tags(rtake_spec, kiln_ast::ids::ListId::EMPTY);
    let mut anon_hash_unsup =
        mangle::AnonIds::with_reflection_mangling(mangle::ReflectionMangling::KilnHashed);
    let hashed_unsuppressed = mangle::mangle_decl(&tu.ast, &mut anon_hash_unsup, rtake_spec);
    assert_ne!(
        hashed_suppressed, hashed_unsuppressed,
        "KilnHashed sub-mangler lost `suppressed`: both hashed to {hashed_suppressed}"
    );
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

/// WP-4384: while standard lookup (`[temp.dep.type]/5.4`) resolves qualified
/// names found in non-dependent bases of a class with a dependent base, clang
/// treats them as dependent (`CXXRecordDecl::hasAnyDependentBases`). Verify
/// that kiln's Itanium mangling matches clang (`sr1DE...` vs `sr1DIT_EE...`
/// and `N1DIT_E...E` / `NNS0_IT_EE...E`) across both clang 19 and clang 22 on
/// both `aarch64` and `x86_64`.
#[test]
fn dependent_base_lookup_matches_clang_19_and_22() {
    mangling_matches_both_oracles("dependent_base_lookup.cpp", 100);
}

/// WP-4553: a resolved inherited reference can make a friend member-like.
#[test]
fn inherited_friend_constraints_match_clang_19_and_22() {
    mangling_matches_both_oracles("inherited_friend_constraints.cpp", 7);
}

/// WP-4553: inherited type aliases can also make a friend member-like.
#[test]
fn inherited_friend_alias_constraints_match_clang_19_and_22() {
    mangling_matches_both_oracles("inherited_friend_alias_constraints.cpp", 5);
}

/// WP-4561: emitted constraint manglings retain the partial specialization's
/// written qualifier for inherited references through a dependent base.
#[test]
fn partial_friend_constraints_match_clang_19_and_22() {
    mangling_matches_both_oracles("partial_friend_constraints.cpp", 4);
}

/// WP-4405: scoped enum numbering and concept-ids with an injected class name.
#[test]
fn enum_lambda_and_injected_class_match_clang_19_and_22() {
    mangling_matches_both_oracles("enum_lambda_injected_class.cpp", 10);
}

/// WP-4552: nested designators and explicitly braced subobjects have
/// distinct encodings. Array designators mangle their written indices.
#[test]
fn designated_initializers_match_clang_19_and_22() {
    let src = include_str!("../../../tests/mangle/designated_initializers.cpp");
    let expected = BTreeSet::from([
        "_Z12braced_valueIiEDTcmtl4Wrapdi1ailLi3EEEtlT_EES1_",
        "_Z15dependent_indexILi1EiEDTcmtl5ArrayildxT_Li3EEEtlT0_EES1_",
        "_Z15dependent_rangeILi1ELi2EiEDTcmtl5ArrayildXT_T0_Li3EEEtlT1_EES1_",
        "_Z5fieldIiEDTcmtl4Pairdi1yLi3EEtlT_EES1_",
        "_Z5indexIiEDTcmtl5ArrayildxLi1ELi3EEEtlT_EES1_",
        "_Z5rangeIiEDTcmtl5ArrayildXLi1ELi2ELi3EEEtlT_EES1_",
        "_Z6bracedIiEDTcmtl4Wrapdi1aildi1yLi3EEEtlT_EES1_",
        "_Z6directIiEDTcmtl4Pairdi1xilLi3EEEtlT_EES1_",
        "_Z6dottedIiEDTcmtl4Wrapdi1adi1yLi3EEtlT_EES1_",
    ]);
    for &(_, arch) in TRIPLES {
        for compat in [19, 22] {
            let symbols = kiln_emitted_names(src, arch, compat).expect("kiln compile");
            assert_eq!(
                symbols.iter().map(String::as_str).collect::<BTreeSet<_>>(),
                expected,
                "{arch:?} compat {compat}",
            );
        }
    }
    mangling_matches_both_oracles("designated_initializers.cpp", expected.len());
}

/// WP-4405, [expr.prim.lambda.closure]: local enums and the enclosing
/// inline function share a numbering stream at both compatibility levels.
#[test]
fn local_enum_lambda_and_function_lambda_have_distinct_names() {
    let src = "inline int g() {
        enum { z = [] { return 1; }() };
        return [] { return 2; }();
    }
    int use_local() { return g(); }";
    for &(_, arch) in TRIPLES {
        for compat in [19, 22] {
            let symbols = kiln_emitted_names(src, arch, compat).expect("kiln compile");
            assert_eq!(
                symbols.iter().map(String::as_str).collect::<BTreeSet<_>>(),
                BTreeSet::from(["_Z1gv", "_Z9use_localv", "_ZZ1gvENKUlvE0_clEv"]),
                "{arch:?} compat {compat}"
            );
        }
    }
}

/// WP-4405, [expr.prim.lambda.closure]: each generic call operator
/// specialization owns its enum's closure even in Clang 19 compatibility.
#[test]
fn generic_lambda_enum_closures_have_distinct_specialization_names() {
    let src = r"
int init();
template<class T> struct Reg { static int x; };
template<class T> int Reg<T>::x = init();

template<class T> int outer(T) {
  auto generic = [](auto x) {
    enum { e = (&Reg<decltype([] {})>::x != nullptr) };
    return e + sizeof(x);
  };
  return generic(1) + generic('a');
}
template int outer(int);
";
    for &(_, arch) in TRIPLES {
        for compat in [19, 22] {
            let symbols = kiln_emitted_names(src, arch, compat).expect("kiln compile");
            let specializations =
                symbols.iter().map(String::as_str).filter(|s| s.starts_with("_ZN3Reg"));
            assert_eq!(
                specializations.collect::<BTreeSet<_>>(),
                BTreeSet::from([
                    "_ZN3RegIZZ5outerIiEiT_ENKUlS1_E_clIcEEDaS1_EUlvE_E1xE",
                    "_ZN3RegIZZ5outerIiEiT_ENKUlS1_E_clIiEEDaS1_EUlvE_E1xE",
                ]),
                "{arch:?} compat {compat}"
            );
        }
    }
}

/// WP-5245: signatures retain references to the canonical variable template
/// specialization in a non-type argument, a sizeof operand and a decltype operand.
#[test]
fn variable_template_discarded_type_arg_matches_clang_19_and_22() {
    mangling_matches_both_oracles("variable_template_discarded_type_arg.cpp", 4);
}

fn mangling_matches_both_oracles(name: &str, min_symbols: usize) {
    let file = corpus_dir().join(name);
    let src = std::fs::read_to_string(&file).expect("read mangling fixture");
    let mut failures = Vec::new();
    for &(tool, compat) in &[("clang++-19", 19u32), ("clang++-22", 22u32)] {
        for &(triple, arch) in TRIPLES {
            let Some(c) = clang_names_with(tool, &file, triple) else {
                assert!(
                    std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
                    "{tool} not found and KILN_REQUIRE_LLVM=1"
                );
                eprintln!("{tool} not found; skipping compat {compat} [{triple}]");
                continue;
            };
            let theirs = match c {
                Ok(n) => n,
                Err(e) => {
                    failures.push(format!("{tool} [{triple}]: failed: {e}"));
                    continue;
                }
            };
            let ours = match kiln_emitted_names(&src, arch, compat) {
                Ok(n) => n,
                Err(e) => {
                    failures.push(format!("compat {compat} [{triple}]: {e}"));
                    continue;
                }
            };
            if ours != theirs {
                let missing: Vec<_> = theirs.difference(&ours).collect();
                let extra: Vec<_> = ours.difference(&theirs).collect();
                failures.push(format!(
                    "{tool} (compat {compat}) [{triple}]: missing {missing:?}, extra {extra:?}"
                ));
            }
            eprintln!(
                "{name} [{tool}, compat {compat}, {triple}]: {} clang symbols checked",
                theirs.len()
            );
            assert!(
                theirs.len() >= min_symbols,
                "{tool} [{triple}] produced only {} symbols",
                theirs.len()
            );
        }
    }
    assert!(
        failures.is_empty(),
        "{} mangling mismatches in {name}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// WP-5676: a requires-expression that waits for its levels in a signature.
/// The enclosing template's parameter is written as its argument.
#[test]
fn requires_copy_levels_match_clang_19_and_22() {
    mangling_matches_both_oracles("requires_copy_levels.cpp", 30);
}

/// kiln's names of the functions of [`requires_copy_nested_requirements_match_clang22`]
/// that ask for the size, a member or a scoped enumerator of an implicit
/// instantiation, or for `Cst<const O>` in `Cst` (spec/abi.md §8.16). clang instantiates the class for a
/// requirement behind one that is not known yet and has the value or the
/// entity; the name here has the class.
const REQUIRES_COPY_OWN_NAMES: &[&str] = &[
    "_Z10enumeratorI1ZEiP1VIXrqQeqstT_Li1EQeqsr1SIlE2e1Li0EEEE",
    "_Z10inner_sizeI1ZEiP1VIXrqQeqstT_Li1EQeqstNN1XIsE1LE1DELi7EEEE",
    "_Z11nested_sizeI1ZEiP1VIXrqQeqstT_Li1EQeqstN1SIdE1MELi3EEEE",
    "_Z11type_memberI1ZEiP1VIXrqQeqstT_Li1EQsr1SIlE1vEEE",
    "_Z4baseI1ZEiP1VIXrqQeqstT_Li1EQsr4BaseIDiE1vEEE",
    "_Z4sizeI1ZEiP1VIXrqQeqstT_Li1EQeqst1SIbELi1EEEE",
    "_Z4typeI1ZEiP1VIXrqQeqstT_Li1EQeqstN1SIcE1tELi4EEEE",
    "_Z5alignI1ZEiP1VIXrqQeqstT_Li1EQeqat4BaseIDsELi1EEEE",
    "_Z6memberI1ZEiP1VIXrqQeqstT_Li1EQsr1SIiE1vEEE",
    "_Z6nestedI1ZEiP1VIXrqQeqstT_Li1EQsrN1SIfE1ME1kEEE",
    "_Z6objectI1ZEiP1VIXrqQeqstT_Li1EQeqszL_ZN1XIsE1fEELi1EEEE",
    "_Z8own_sizeI1ZEiP1VIXrqQeqstT_Li1EQeqstN1XIsE1LELi5EEEE",
    "_Z9type_sizeI1ZEiP1VIXrqQeqstT_Li1EQeqstN1SIjE1nELi1EEEE",
    "_Z9type_typeI1ZEiP1VIXrqQeqstT_Li1EQeqst1SIlELi1EEEE",
    "_Z4hClsI1ZEiP1VIXrqQeqstT_Li2EQeqstN3ClsI1YE1LELi1EEEE",
    "_Z4hClsI1ZEiP1VIXrqQeqstT_Li2EQeqstN3ClsIS0_E1LELi1EEEE",
    "_Z4hCstI1ZEiP1VIXrqQeqstT_Li2EQeqL_ZN3CstI1YE1sEELi1EQeqsr3CstIKS4_EE1sLi1EEEE",
    "_Z4hCstI1ZEiP1VIXrqQeqstT_Li2EQeqL_ZN3CstIS0_E1sEELi1EQeqsr3CstIKS0_EE1sLi1EEEE",
    "_Z5hEnuCI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4EnuCI1YE1EE1eLi1EEEE",
    "_Z5hEnuCI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4EnuCIS0_E1EE1eLi1EEEE",
    "_Z5hNstBI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrNN4NstBI1YE1BE1EE1eLi1EEEE",
    "_Z5hNstBI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrNN4NstBIS0_E1BE1EE1eLi1EEEE",
    "_Z5hNstEI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4NstEI1YE1L1EE1eLi1EEEE",
    "_Z5hNstEI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4NstEIS0_E1L1EE1eLi1EEEE",
    "_Z5hNstTI1ZEiP1VIXrqQeqstT_Li2EQeqstNN4NstTI1YE1LE1DELi1EEEE",
    "_Z5hNstTI1ZEiP1VIXrqQeqstT_Li2EQeqstNN4NstTIS0_E1LE1DELi1EEEE",
    "_Z5hOwnEI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4OwnEI1YE1EE1eLi1EEEE",
    "_Z5hOwnEI1ZEiP1VIXrqQeqstT_Li2EQeqcvisrN4OwnEIS0_E1EE1eLi1EEEE",
    "_Z9hClsLaterI1ZEiP1VIXrqQeqstT_Li2EQeqstN8ClsLaterI1YE1LELi1EEEE",
    "_Z9hClsLaterI1ZEiP1VIXrqQeqstT_Li2EQeqstN8ClsLaterIS0_E1LELi1EEEE",
];

/// WP-5676: the forms with nested requirements, which clang 19 rejects:
/// clang 22's names, at both levels, also where a requirement names a
/// member of `M`; [`REQUIRES_COPY_OWN_NAMES`] has the others. Two functions
/// over `M<Y>::A` and `M<Z>::A` have two.
#[test]
fn requires_copy_nested_requirements_match_clang22() {
    let dir = corpus_dir();
    let files = [("names", 29), ("members-run", 62), ("classes", 25)].map(|(name, least)| {
        let test = format!("p5-requirement-copy-{name}.cpp");
        (dir.join("../conformance/expr.prim.req.general").join(test), least)
    });
    let two = "
struct Y { char c[1]; }; struct Z { char c[2]; };
template <bool B> struct V {};
template <class O> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
template <class T> int h(typename M<Y>::template A<T> *) { return 1; }
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
int a = h<Z>((V<true> *)nullptr), b = h<Z>((V<false> *)nullptr);
template <class O> struct L {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires [] { return sizeof(O) == 1; }(); }>;
};
template <class T> int l(typename L<Y>::template A<T> *, typename L<Z>::template A<T> *) { return 1; }
int c = l<Z>(nullptr, nullptr);
template <class O> struct P {
  static constexpr int s = sizeof(O);
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires P<O>::s == 1; }>;
};
template <class O> struct Q {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires P<O>::s == 1; }>;
};
template <class T> int p(typename P<Y>::template A<T> *, typename Q<Y>::template A<T> *) { return 1; }
template <class T> int q(typename Q<Y>::template A<T> *, typename P<Y>::template A<T> *) { return 1; }
int d = p<Z>(nullptr, nullptr) + q<Z>(nullptr, nullptr);
";
    for &(triple, arch) in TRIPLES {
        for compat in [19, 22] {
            let ours = kiln_names_compat(two, arch, compat).expect("two functions");
            for name in [
                "_Z1hI1ZEiP1VIXrqQeqstT_Li2EQeqLm1ELi1EEEE",
                "_Z1hI1ZEiP1VIXrqQeqstT_Li2EQeqLm2ELi1EEEE",
                // The second closure is no back-reference to the first.
                "_Z1lI1ZEiP1VIXrqQeqstT_Li2EQclLN1LI1YEUt_3$_0EEEEEEPS1_IXrqQeqstS2_Li2EQclLNS3_IS0_EUt_3$_0EEEEEE",
                // `P<O>` is known in `P` only, not in `Q` (kiln's names).
                "_Z1pI1ZEiP1VIXrqQeqstT_Li2EQeqL_ZN1PI1YE1sEELi1EEEEPS1_IXrqQeqstS2_Li2EQeqsr1PIS4_EE1sLi1EEEE",
                "_Z1qI1ZEiP1VIXrqQeqstT_Li2EQeqsr1PI1YEE1sLi1EEEEPS1_IXrqQeqstS2_Li2EQeqL_ZN1PIS3_E1sEELi1EEEE",
            ] {
                assert!(ours.contains(name), "[{triple}] {compat}: no {name} in {ours:#?}");
            }
        }
        for (file, least) in &files {
            let Some(theirs) = clang_names_with("clang++-22", file, triple) else { continue };
            let theirs = theirs.expect("clang++-22 compile");
            assert!(theirs.len() >= *least, "[{triple}] {theirs:#?}");
            let header = "Inputs/p5-requirement-copy-classes.h";
            let text = std::fs::read_to_string(file.with_file_name(header)).expect("read");
            let src = std::fs::read_to_string(file).expect("read the test");
            let src = src.replace(&format!("#include \"{header}\""), &text);
            for compat in [19, 22] {
                let ours = kiln_names_compat(&src, arch, compat).expect("kiln parse");
                for name in &theirs {
                    // The part in front of the signature, `_Z4sizeI1ZE`.
                    let function = name.split_inclusive("I1ZE").next().unwrap_or(name);
                    let own = REQUIRES_COPY_OWN_NAMES.iter().filter(|n| n.starts_with(function));
                    if own.clone().next().is_some() {
                        let has = own.into_iter().all(|&n| ours.contains(n));
                        assert!(has, "[{triple}] {compat}: {function} in {ours:#?}");
                    } else {
                        assert!(ours.contains(name), "[{triple}] {compat}: no {name} in {ours:#?}");
                    }
                }
            }
        }
    }
}

#[test]
fn wp4350_wp4351_match_clang22_on_both_arches() {
    let dir = corpus_dir();
    let files = [
        dir.join("lambda_in_member_requires_clause.cpp"),
        dir.join("constrained_friend_member_qualifier.cpp"),
    ];
    for file in &files {
        let src = std::fs::read_to_string(file).expect("read mangle test");
        for &(triple, arch) in TRIPLES {
            let Some(clang_syms) = clang_names_with("clang++-22", file, triple) else {
                continue;
            };
            let clang_syms = clang_syms.expect("clang++-22 compile");
            let kiln_syms = kiln_names_compat(&src, arch, 22).expect("kiln parse");
            for sym in &clang_syms {
                assert!(
                    kiln_syms.contains(sym),
                    "{} [{triple}] (clang-22): kiln missing {sym}",
                    file.display()
                );
            }
        }
    }
}

/// WP-4861, [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8: closures in a
/// namespace share one numbering stream keyed by the namespace's primary
/// (first) declaration, unwrapping transparent `LinkageSpec` and `Export`
/// blocks, across both compat 19 and compat 22 and both target architectures.
#[test]
fn wp4861_namespace_and_reopened_namespace_closures_have_distinct_names() {
    // 1. Single namespace with `extern "C++"` alias: matches clang 19 and
    //    avoids clang 22's collision at `_ZNK1NUlvE_clEv`.
    let single_ns = include_str!(
        "../../../tests/conformance/expr.prim.lambda/alias-linkage-spec-namespace-collision-run.cpp"
    );
    for &(triple, arch) in TRIPLES {
        let clang19 = clang_names_src("clang++-19", single_ns, triple).map(|r| r.expect("clang19"));
        for compat in [19, 22] {
            let symbols = kiln_emitted_names(single_ns, arch, compat).expect("kiln compile");
            assert!(
                symbols.contains("_ZNK1NUlvE_clEv") && symbols.contains("_ZNK1NUlvE0_clEv"),
                "single-namespace [{triple}] compat {compat}: expected both closure symbols in {symbols:?}"
            );
            if compat == 19
                && let Some(ref c19) = clang19
            {
                assert_eq!(
                    &symbols, c19,
                    "single-namespace [{triple}] compat 19 should match clang++-19"
                );
            }
        }
    }

    // 2. Reopened namespace + `extern "C++"` alias (distinct symbols at both
    //    compat 19 and compat 22).
    let reopened_alias = r#"
namespace N { template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } }; }
namespace N { extern "C++" { template<class T> using LA = decltype([]{ return 2; }); } }
template<class U> int tf() { return N::LA<U>{}(); }
int entry() { return N::A<>{}.f() * 10 + tf<int>(); }
"#;
    // 3. Reopened namespace without alias (distinct symbols at both compat 19
    //    and compat 22).
    let reopened_plain = r"
namespace N { template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } }; }
namespace N { template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } }; }
int entry() { return N::A<>{}.f() * 10 + N::B<>{}.f(); }
";
    for (label, src) in [("reopened-alias", reopened_alias), ("reopened-plain", reopened_plain)] {
        for &(_, arch) in TRIPLES {
            for compat in [19, 22] {
                let symbols = kiln_emitted_names(src, arch, compat).expect("kiln compile");
                assert!(
                    symbols.contains("_ZNK1NUlvE_clEv") && symbols.contains("_ZNK1NUlvE0_clEv"),
                    "{label} [{arch:?}] compat {compat}: expected both closure symbols in {symbols:?}"
                );
            }
        }
    }

    // 4. Reopened inline, nested (`A::B`), and anonymous namespaces, plus a
    //    variable template in a reopened namespace using an `extern "C++"`
    //    NTTP-lambda alias from an earlier reopening.
    let extra = r#"
template<auto F> struct Box { static int get() { return F(); } };
namespace O { inline namespace I { template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } }; } }
namespace O { inline namespace I { template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } }; } }
namespace P { namespace Q { template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } }; } }
namespace P::Q { template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } }; }
namespace { template<class T = decltype([]{ return 1; })> struct AnonA { int f() { return T{}(); } }; }
namespace { template<class T = decltype([]{ return 2; })> struct AnonB { int f() { return T{}(); } }; }
namespace V { extern "C++" { template<class T> using LB = Box<[]{ return 3; }>; } }
namespace V { template<class T> inline auto vt = LB<T>{}; }
int entry() {
  return O::A<>{}.f() + O::B<>{}.f() + P::Q::A<>{}.f() + P::Q::B<>{}.f()
       + AnonA<>{}.f() + AnonB<>{}.f() + V::vt<int>.get();
}
"#;
    for &(_, arch) in TRIPLES {
        for compat in [19, 22] {
            let symbols = kiln_emitted_names(extra, arch, compat).expect("kiln compile");
            for expected in [
                "_ZNK1O1IUlvE_clEv",
                "_ZNK1O1IUlvE0_clEv",
                "_ZNK1P1QUlvE_clEv",
                "_ZNK1P1QUlvE0_clEv",
                "_ZNK12_GLOBAL__N_1UlvE_clEv",
                "_ZNK12_GLOBAL__N_1UlvE0_clEv",
                "_ZNK1V2vtIiEMUlvE_clEv",
            ] {
                assert!(
                    symbols.contains(expected),
                    "extra [{arch:?}] compat {compat}: missing {expected} in {symbols:?}"
                );
            }
        }
    }
}
