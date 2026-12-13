//! Expression and statement lowering against the clang oracle
//! (spec/codegen.md §6 "Unit corpus").
//!
//! Each case is a small C++ program. It is parsed with `parse_tu` for
//! `aarch64-unknown-linux-gnu`, lowered, printed and run through
//! `opt-19 -S -passes=verify`. `Exact` cases are also compiled by
//! `clang++-19 -S -emit-llvm -O0 -std=c++26 -moutline-atomics` and, after both texts are
//! normalized (see [`normalize`]), must be identical. `VerifyOnly` cases
//! have a documented deviation (spec/codegen.md "Deviations"). Without
//! `opt-19` / `clang++-19` the corresponding checks are skipped.
//!
//! `KILN_CASE=<name>` runs one case and prints both IR texts.

use std::fmt::Write as _;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Must match clang exactly after normalization.
    Exact,
    /// Must verify; the clang diff is a documented deviation.
    VerifyOnly,
}
use Mode::{Exact, VerifyOnly};

const TRIPLE: &str = "aarch64-unknown-linux-gnu";
const IDENT: &str = "kiln";

/// Lowers `src` with kiln.
fn kiln_ir(src: &str) -> Result<String, String> {
    kiln_ir_for(src, CodegenOptions::default().llvm_major)
}

/// Lowers `src` with kiln for the IR of LLVM `llvm_major`.
fn kiln_ir_for(src: &str, llvm_major: u32) -> Result<String, String> {
    kiln_ir_compat(src, llvm_major, 19)
}

/// [`kiln_ir_for`] at `-fclang-compat=<clang_compat>`.
fn kiln_ir_compat(src: &str, llvm_major: u32, clang_compat: u32) -> Result<String, String> {
    kiln_ir_arch(src, Arch::AArch64, llvm_major, clang_compat)
}

/// [`kiln_ir_compat`] for target `arch`.
fn kiln_ir_arch(
    src: &str,
    arch: Arch,
    llvm_major: u32,
    clang_compat: u32,
) -> Result<String, String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target.clone(),
        &ParseOptions { clang_compat, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if !errors.is_empty() {
        return Err(format!("parse errors: {errors:?}"));
    }
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        exceptions: true,
        ident: IDENT.to_owned(),
        llvm_major,
        // The oracle is clang 19 (`clang-19` below).
        clang_compat,
        // clang's `new T[n]` passes SIZE_MAX for an invalid bound; kiln's [expr.new]/8
        // check is compared elsewhere (`-fno-kiln-new-bound-check`).
        bad_array_new_length: false,
        ..CodegenOptions::default()
    };
    let m = emit(&mut tu.ast, &mut tu.oven, &target, &opts).map_err(|e| format!("codegen: {e}"))?;
    Ok(m.to_string())
}

/// Runs `prog args` with `input` on stdin; `None` when `prog` is missing.
fn pipe(prog: &str, args: &[&str], input: &str) -> Option<Result<String, String>> {
    let Ok(mut child) = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return None;
    };
    {
        let mut stdin = child.stdin.take().expect("stdin");
        let _ = stdin.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().expect("wait");
    if out.status.success() {
        Some(Ok(String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Some(Err(String::from_utf8_lossy(&out.stderr).into_owned()))
    }
}

fn opt(ir: &str) -> Option<Result<String, String>> {
    pipe("opt-19", &["-S", "-passes=verify", "-o", "-"], ir)
}

/// [dcl.fct.def.coroutine]: `__builtin_coro_end` (clang
/// `EmitCoroutineIntrinsic`) uses LLVM 19's `i1 @llvm.coro.end` and LLVM
/// 22's `void` one plus `llvm.coro.is_in_ramp()` for its result
/// (spec/codegen.md "LLVM 22 `coro.end`"); each verifies with its own
/// `opt` when that is installed.
#[test]
fn coro_end_follows_llvm_major() {
    let src = "bool f(void* p) { return __builtin_coro_end(p, false); }";
    for (major, want, unwanted) in [
        (19, "call i1 @llvm.coro.end(ptr", "llvm.coro.is_in_ramp"),
        (22, "call void @llvm.coro.end(ptr", "call i1 @llvm.coro.end"),
    ] {
        let ir = kiln_ir_for(src, major).expect("lowers");
        assert!(ir.contains(want), "LLVM {major}: {ir}");
        assert!(!ir.contains(unwanted), "LLVM {major}: {ir}");
        if major == 22 {
            assert!(ir.contains("call i1 @llvm.coro.is_in_ramp()"), "{ir}");
            assert!(ir.contains("declare i1 @llvm.coro.is_in_ramp() #"), "{ir}");
        }
        let verify = ["-S", "-passes=verify", "-o", "-"];
        if let Some(r) = pipe(&format!("opt-{major}"), &verify, &ir) {
            r.unwrap_or_else(|e| panic!("opt-{major}: {e}\n{ir}"));
        }
    }
}

/// clang `createCoroData`: a hand-written `__builtin_coro_id` is
/// remembered for later `coro.alloc`/`begin`/`free` calls, but only one
/// per function and none inside a C++ coroutine
/// ([dcl.fct.def.coroutine]; spec/codegen.md §7p).
#[test]
fn hand_written_coro_id() {
    let ok = "void f() { __builtin_coro_id(0, nullptr, nullptr, nullptr); \
              (void)__builtin_coro_alloc(); }";
    let ir = kiln_ir(ok).expect("lowers");
    assert!(!ir.contains("presplitcoroutine"), "{ir}");
    let twice = "void f() { __builtin_coro_id(0, nullptr, nullptr, nullptr); \
                 __builtin_coro_id(0, nullptr, nullptr, nullptr); }";
    let e = kiln_ir(twice).expect_err("second coro.id");
    assert!(e.contains("only one __builtin_coro_id can be used in a function"), "{e}");
}

/// A coroutine library and parameters of each ABI kind for the
/// `!coro.outside.frame` tests (WP-1374).
const CORO_PARAMS: &str = "\
namespace std {\n\
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };\n\
template <class P = void> struct coroutine_handle {\n\
  void* p;\n\
  static coroutine_handle from_address(void* a) noexcept { return {a}; }\n\
  void* address() const noexcept { return p; }\n\
};\n\
struct suspend_always {\n\
  bool await_ready() const noexcept { return false; }\n\
  template <class H> void await_suspend(H) const noexcept {}\n\
  void await_resume() const noexcept {}\n\
};\n\
}\n\
struct task {\n\
  struct promise_type {\n\
    task get_return_object() { return {}; }\n\
    std::suspend_always initial_suspend() noexcept { return {}; }\n\
    std::suspend_always final_suspend() noexcept { return {}; }\n\
    void return_void() {}\n\
    void unhandled_exception() {}\n\
  };\n\
};\n\
struct NT { int x; NT(int); NT(NT&&); ~NT(); };\n\
struct [[clang::trivial_abi]] TA { long x; TA(long); TA(TA&&); ~TA(); };\n\
struct TC { int a, b; };\n\
struct Big { long a, b, c, d, e; };\n\
struct E {};\n\
void use(int);\n\
task f(NT n, TA t, TC c, int i, int& r, Big b, E e, double d, int&& rr) {\n\
  co_await std::suspend_always{}; use(n.x + t.x + c.a + i + r + b.a + d + rr); }\n\
struct S { int m; task mem(int i) { co_await std::suspend_always{}; use(m + i); } };\n\
task S_inst(S& s) { return s.mem(1); }\n\
auto lam = [k = 5](int i) -> task { co_await std::suspend_always{}; use(k + i); };\n\
task lam_inst() { return lam(2); }\n\
auto lam2 = [k = 5](this auto self, int i) -> task { co_await std::suspend_always{}; use(k + i); };\n\
task lam2_inst() { return lam2(2); }\n\
struct T { int m; task star() { return [*this](this auto self) -> task {\n\
  co_await std::suspend_always{}; use(m); }(); } };\n\
task T_inst(T& t) { return t.star(); }\n\
int plain(TA t, int i) { return i; }\n\
";

/// The types of function `name`'s allocas that carry `!coro.outside.frame`.
fn outside_frame(ir: &str, name: &str) -> Vec<String> {
    let start = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains(&format!("@{name}(")))
        .unwrap_or_else(|| panic!("no definition of {name}: {ir}"));
    ir.lines()
        .skip(start + 1)
        .take_while(|l| *l != "}")
        .filter(|l| l.contains(" = alloca ") && l.contains("!coro.outside.frame"))
        .map(|l| {
            let t = l.split(" = alloca ").nth(1).unwrap_or("");
            t.split(',').next().unwrap_or("").to_owned()
        })
        .collect()
}

/// [dcl.fct.def.coroutine]/13 (WP-1374): a coroutine's own parameter
/// allocas stay outside its frame, as clang 22 marks them (clang 19
/// marks none; kiln marks them at every compat level): each parameter
/// passed directly or coerced (including a reference's pointer and a
/// callee-destroyed `trivial_abi` class), not the spill of one passed
/// indirectly, not `this`, not an ordinary function's, and not the
/// explicit object parameter of a lambda capturing `*this` (its body
/// reaches the captured object through it). Both targets: on x86-64 `Big`
/// is `byval` (no alloca), on `AArch64` it is a pointer whose spill stays
/// in the frame.
#[test]
fn coroutine_parameter_allocas_outside_the_frame() {
    let direct = ["%struct.TA", "%struct.TC", "%struct.E", "i32", "ptr", "double", "ptr"];
    for arch in [Arch::AArch64, Arch::X86_64] {
        for compat in [19, 22] {
            let ir = kiln_ir_arch(CORO_PARAMS, arch, CodegenOptions::default().llvm_major, compat)
                .expect("lowers");
            let at = format!("{arch:?} compat {compat}");
            assert_eq!(outside_frame(&ir, "_Z1f2NT2TA2TCiRi3Big1EdOi"), direct, "{at}: {ir}");
            assert_eq!(outside_frame(&ir, "_ZN1S3memEi"), ["i32"], "{at}: {ir}");
            assert_eq!(outside_frame(&ir, "\"_ZNK3$_0clEi\""), ["i32"], "{at}: {ir}");
            assert_eq!(
                outside_frame(&ir, "\"_ZNH3$_1clIS_EE4taskT_i\""),
                ["%class.anon.0", "i32"],
                "{at}: {ir}"
            );
            for none in ["_Z5plain2TAi", "_Z6S_instR1S"] {
                assert!(outside_frame(&ir, none).is_empty(), "{at} {none}: {ir}");
            }
            let star = ir
                .lines()
                .find(|l| {
                    l.starts_with("define ")
                        && l.contains("ZZN1T4starEv")
                        && l.contains("clI")
                        && !l.contains("wrapper")
                })
                .and_then(|l| l.split('@').nth(1))
                .and_then(|l| l.split('(').next())
                .unwrap_or_else(|| panic!("the *this lambda: {ir}"));
            assert!(outside_frame(&ir, star).is_empty(), "{at}: {ir}");
        }
    }
}

/// `-moutline-atomics`: clang 19 enables the feature by default only when
/// it finds a GCC installation for the target, which an x86-64 host
/// cross-targeting aarch64 lacks (see `ir_vs_clang`'s `pinned_flags`); kiln's
/// [`CodegenOptions`] default is on.
fn clang_ir(src: &str) -> Option<Result<String, String>> {
    let target = format!("--target={TRIPLE}");
    pipe(
        "clang++-19",
        &[
            "-x",
            "c++",
            "-",
            "-S",
            "-emit-llvm",
            "-O0",
            "-std=c++26",
            &target,
            "-moutline-atomics",
            "-o",
            "-",
        ],
        src,
    )
}

/// Normalizes `opt -S` output for comparison: drops the `ModuleID`
/// comment, `source_filename`, the `llvm.ident` named metadata and its
/// string node. `opt` itself renumbers attribute groups by first use and
/// canonicalizes value numbering.
fn normalize(s: &str) -> String {
    let mut out = String::new();
    for line in s.lines() {
        if line.starts_with("; ModuleID")
            || line.starts_with("source_filename")
            || line.starts_with("!llvm.ident")
            || (line.starts_with('!')
                && line.contains(" = !{!\"")
                && (line.contains("clang version")
                    || line.ends_with(&format!("!{{!\"{IDENT}\"}}"))))
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// One case's outcome.
enum Outcome {
    Exact,
    Differs(String),
    Skipped,
}

fn run_case(name: &str, src: &str) -> Result<Outcome, String> {
    let ir = kiln_ir(src)?;
    let Some(v) = opt(&ir) else { return Ok(Outcome::Skipped) };
    let ours = v.map_err(|e| format!("opt-19 rejects kiln IR:\n{e}\n{ir}"))?;
    let Some(c) = clang_ir(src) else { return Ok(Outcome::Skipped) };
    let c = c.map_err(|e| format!("clang++-19 failed: {e}"))?;
    let theirs =
        opt(&c).expect("opt-19 present").map_err(|e| format!("opt-19 rejects clang IR: {e}"))?;
    let (a, b) = (normalize(&ours), normalize(&theirs));
    if std::env::var("KILN_CASE").is_ok_and(|c| c == name) {
        eprintln!("==== kiln ====\n{a}\n==== clang ====\n{b}");
    }
    if a == b { Ok(Outcome::Exact) } else { Ok(Outcome::Differs(diff(&a, &b))) }
}

/// A minimal line diff: the first differing region with context.
fn diff(a: &str, b: &str) -> String {
    let al: Vec<&str> = a.lines().collect();
    let bl: Vec<&str> = b.lines().collect();
    let mut i = 0;
    while i < al.len() && i < bl.len() && al[i] == bl[i] {
        i += 1;
    }
    let lo = i.saturating_sub(3);
    let mut s = String::new();
    for l in &al[lo..al.len().min(i + 8)] {
        let _ = writeln!(s, "kiln : {l}");
    }
    for l in &bl[lo..bl.len().min(i + 8)] {
        let _ = writeln!(s, "clang: {l}");
    }
    s
}

#[test]
fn lowering_matches_clang() {
    let only = std::env::var("KILN_CASE").ok();
    let mut exact = 0;
    let mut total = 0;
    let mut failures = Vec::new();
    let mut deviations = Vec::new();
    for &(name, mode, src) in CASES {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        total += 1;
        match run_case(name, src) {
            Ok(Outcome::Exact) => {
                exact += 1;
                if mode == VerifyOnly {
                    deviations.push(format!("{name}: now exact; mark it Exact"));
                }
            }
            Ok(Outcome::Differs(d)) => match mode {
                Exact => failures.push(format!("{name}: differs from clang\n{d}")),
                VerifyOnly => deviations.push(format!("{name}: verify-only")),
            },
            Ok(Outcome::Skipped) => {}
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    eprintln!("lowering: {exact}/{total} exact");
    for d in &deviations {
        eprintln!("  {d}");
    }
    assert!(failures.is_empty(), "{} failing case(s):\n{}", failures.len(), failures.join("\n"));
}

/// Signed multiplication overflow wider than 64 bits is expanded inline
/// (spec/codegen.md §3, "Builtins"; a documented deviation from clang,
/// whose `llvm.smul.with.overflow.i128` lowers to compiler-rt's
/// `__muloti4`, which libgcc lacks): the magnitudes go through
/// `llvm.umul.with.overflow`, and no `smul` intrinsic remains.
#[test]
fn wide_signed_mul_overflow_is_inline() {
    let src = "bool f(__int128 a, __int128 b, __int128 *r) { return __builtin_mul_overflow(a, b, r); }\n\
               bool g(__int128 a, __int128 b, unsigned __int128 *r) { return __builtin_mul_overflow(a, b, r); }\n\
               bool h(long long a, unsigned long long b, __int128 *r) { return __builtin_mul_overflow(a, b, r); }\n\
               bool k(long long a, long long b, long long *r) { return __builtin_mul_overflow(a, b, r); }\n";
    let ir = kiln_ir(src).unwrap_or_else(|e| panic!("kiln failed: {e}"));
    assert!(!ir.contains("@llvm.smul.with.overflow.i128"), "{ir}");
    assert!(!ir.contains("@llvm.smul.with.overflow.i129"), "{ir}");
    assert!(ir.contains("@llvm.umul.with.overflow.i128("), "{ir}");
    assert!(ir.contains("@llvm.umul.with.overflow.i129("), "{ir}");
    // 64 bits and narrower keep the intrinsic (no libcall there).
    assert!(ir.contains("@llvm.smul.with.overflow.i64("), "{ir}");
    if let Some(r) = opt(&ir) {
        r.unwrap_or_else(|e| panic!("IR does not verify: {e}\n{ir}"));
    }
}

/// [temp.inst]/3: a `cleanup` argument in a template names the
/// instantiation's function (spec/sema.md §4.5): a static member of the
/// current instantiation, unqualified or qualified, and a local class's
/// member are the specialization's, and the template definition's are
/// never emitted; a block-scope declaration and a namespace-scope function
/// keep their one symbol. clang 19 and 22 call the definition's function
/// (a documented deviation, matching GCC), so `tests/codegen` cannot hold
/// it; each compat level is checked.
#[test]
fn template_cleanup_calls_the_specialization() {
    let src = "void cl(int*);\n\
               template<class T> int f7() { void cl2(int*); int v __attribute__((cleanup(cl2))) = 0; \
               int w __attribute__((cleanup(cl))) = 0; return 0; }\n\
               int u7 = f7<int>();\n\
               void cl2(int*) {}\n\
               template<class T> struct C { static void sf(int*) {} \
               int g() { int v __attribute__((cleanup(sf))) = 0; return 0; } \
               int q() { int v __attribute__((cleanup(C<T>::sf))) = 0; return 0; } };\n\
               int u8 = C<int>().g() + C<int>().q();\n\
               template<class T> int f9() { struct L { static void lf(int*) {} \
               int m() { int v __attribute__((cleanup(lf))) = 0; return 0; } }; return L().m(); }\n\
               int u9 = f9<int>();\n";
    let major = CodegenOptions::default().llvm_major;
    for compat in [19, 22] {
        let ir = kiln_ir_compat(src, major, compat).unwrap_or_else(|e| panic!("kiln failed: {e}"));
        let calls = |sym: &str| {
            ir.lines()
                .filter(|l| {
                    let l = l.trim_start();
                    (l.starts_with("call void @") || l.starts_with("invoke void @"))
                        && l.contains(&format!("@{sym}("))
                })
                .count()
        };
        assert_eq!(calls("_ZN1CIiE2sfEPi"), 2, "{compat}: {ir}");
        assert_eq!(calls("_ZZ2f9IiEivEN1L2lfEPi"), 1, "{compat}: {ir}");
        assert_eq!(calls("_Z3cl2Pi"), 2, "{compat}: {ir}");
        assert_eq!(calls("_Z2clPi"), 1, "{compat}: {ir}");
        assert!(
            ir.contains("define linkonce_odr dso_local void @_ZN1CIiE2sfEPi("),
            "{compat}: {ir}"
        );
        assert!(!ir.contains("_ZN1C2sfEPi"), "{compat}: {ir}");
        assert!(!ir.contains("_ZZ2f9vEN1L2lfEPi"), "{compat}: {ir}");
        if let Some(r) = opt(&ir) {
            r.unwrap_or_else(|e| panic!("IR does not verify: {e}\n{ir}"));
        }
    }
}

/// [temp.inst]/3, [temp.expl.spec]: a `cleanup` argument naming a
/// specialization of a member function template of the current
/// instantiation (spec/landed/codegen/WP-807.md) calls the specialization
/// of the instantiation's member template with the same arguments: written
/// `sf<char>`, `sf<int>`, `su<int>` (parameter `U *`), `C::sf<char>` or
/// `C<T>::template sf<char>`, also from a nested class and a local class.
/// An existing specialization is the one called: an explicit
/// specialization (defined, not `linkonce_odr`), one declared by an
/// unevaluated `sizeof` before or after the use. No symbol of the
/// template definition is referenced.
#[test]
fn template_cleanup_calls_the_member_template_specialization() {
    let src = "template<class T> struct C {\n\
                 template<class U> static void sf(int*) {}\n\
                 template<class U> static void su(U*) {}\n\
                 int a() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; }\n\
                 int b() { int v [[gnu::cleanup(sf<int>)]] = 0; return v; }\n\
                 int c() { int v [[gnu::cleanup(su<int>)]] = 0; return v; }\n\
                 int e() { int v __attribute__((cleanup(C::sf<char>))) = 0; return v; }\n\
                 int f() { int v __attribute__((cleanup(C<T>::template sf<char>))) = 0; return v; }\n\
               };\n\
               template<class T> struct O {\n\
                 template<class U> static void of(int*) {}\n\
                 struct I { template<class U> static void inf(int*) {}\n\
                   int h() { int v [[gnu::cleanup(inf<short>)]] = 0; \
                   int w [[gnu::cleanup(of<short>)]] = 0; return v + w; } };\n\
               };\n\
               template<class T> struct LC {\n\
                 template<class U> static void sf(int*) {}\n\
                 int g() { struct L { int m() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; } }; \
                 return L().m(); }\n\
               };\n\
               template<class T> struct P {\n\
                 template<class U> static void sf(int*) {}\n\
                 int g() { int v [[gnu::cleanup(sf<int>)]] = 0; return v; }\n\
                 int h() { int v [[gnu::cleanup(sf<short>)]] = 0; return v; }\n\
                 int k() { int v [[gnu::cleanup(sf<long>)]] = 0; return v; }\n\
               };\n\
               template<> template<> void P<int>::sf<int>(int*) {}\n\
               unsigned long z1 = sizeof(&P<int>::sf<short>);\n\
               int u = C<char>().a() + C<char>().b() + C<char>().c() + C<char>().e() \
               + C<double>().f() + O<double>::I().h() + LC<double>().g() \
               + P<int>().g() + P<int>().h() + P<int>().k();\n\
               unsigned long z2 = sizeof(&P<int>::sf<long>);\n";
    let major = CodegenOptions::default().llvm_major;
    for compat in [19, 22] {
        let ir = kiln_ir_compat(src, major, compat).unwrap_or_else(|e| panic!("kiln failed: {e}"));
        let calls = |sym: &str| {
            ir.lines()
                .filter(|l| {
                    let l = l.trim_start();
                    (l.starts_with("call void @") || l.starts_with("invoke void @"))
                        && l.contains(&format!("@{sym}("))
                })
                .count()
        };
        for (sym, n) in [
            ("_ZN1CIcE2sfIcEEvPi", 2),
            ("_ZN1CIcE2sfIiEEvPi", 1),
            ("_ZN1CIcE2suIiEEvPT_", 1),
            ("_ZN1CIdE2sfIcEEvPi", 1),
            ("_ZN1OIdE1I3infIsEEvPi", 2),
            ("_ZN1OIdE2ofIsEEvPi", 1),
            ("_ZN2LCIdE2sfIcEEvPi", 1),
            ("_ZN1PIiE2sfIiEEvPi", 1),
            ("_ZN1PIiE2sfIsEEvPi", 1),
            ("_ZN1PIiE2sfIlEEvPi", 1),
        ] {
            assert_eq!(calls(sym), n, "{compat}: {sym}: {ir}");
        }
        // The explicit specialization is the one defined.
        assert!(ir.contains("define dso_local void @_ZN1PIiE2sfIiEEvPi("), "{compat}: {ir}");
        for def in ["_ZN1C2sf", "_ZN1C2su", "_ZN1O2of", "_ZN1O1I3inf", "_ZN2LC2sf", "_ZN1P2sf"] {
            assert!(!ir.contains(def), "{compat}: {def}: {ir}");
        }
        if let Some(r) = opt(&ir) {
            r.unwrap_or_else(|e| panic!("IR does not verify: {e}\n{ir}"));
        }
    }
}

/// clang's `annotate` on a statement ([dcl.attr.grammar]/5, [stmt.pre]/1;
/// WP-1113): clang 22 accepts it and emits nothing for it, so the IR is
/// that of the same statements without it (spec/codegen.md "clang
/// `annotate`"). clang 19 rejects it, so `tests/codegen` cannot hold it.
#[test]
fn statement_annotate_emits_nothing() {
    let body = |a: [&str; 4]| {
        format!(
            "int stmt(int x) {{\n  {}x = 2;\n  {}{{ x++; }}\n  \
             {}for (int i = 0; i < 2; ++i) x += i;\n  {}return x;\n}}\n",
            a[0], a[1], a[2], a[3]
        )
    };
    let with = body([
        "[[clang::annotate(\"st\")]] ",
        "[[clang::annotate(\"st2\")]] ",
        "[[clang::annotate(\"st3\", 1)]] ",
        "[[clang::annotate(\"st4\")]] ",
    ]);
    let major = CodegenOptions::default().llvm_major;
    let ir = kiln_ir_compat(&with, major, 22).unwrap_or_else(|e| panic!("kiln failed: {e}"));
    let plain = kiln_ir_compat(&body([""; 4]), major, 22).unwrap_or_else(|e| panic!("{e}"));
    assert!(!ir.contains("annotation"), "{ir}");
    assert_eq!(ir, plain);
}

/// [intro.abstract]/5 (P1494R5): `__builtin_observable_checkpoint()`
/// (GCC's builtin behind `std::observable_checkpoint`) is an empty
/// `asm sideeffect` with a memory clobber, `nounwind` (spec/codegen.md
/// "Observable checkpoints"). A store before it survives undefined
/// behaviour after it at `-O2`, where it is otherwise removed.
#[test]
fn observable_checkpoint_is_an_opaque_barrier() {
    let src = "int g;\n\
               void with_cp() { g = 1; __builtin_observable_checkpoint(); __builtin_unreachable(); }\n\
               void without() { g = 1; __builtin_unreachable(); }\n";
    let ir = kiln_ir(src).unwrap_or_else(|e| panic!("kiln failed: {e}"));
    let call = "call void asm sideeffect \"\", \"~{memory}\"() #";
    let at = ir.find(call).unwrap_or_else(|| panic!("{ir}"));
    let group = ir[at + call.len()..].split_whitespace().next().expect("attribute group");
    assert!(ir.contains(&format!("attributes #{group} = {{ nounwind }}")), "{ir}");
    // No call to a declared function: nothing for LTO to see through.
    assert!(!ir.contains("@__builtin_observable_checkpoint"), "{ir}");
    let optimizable = ir.replace(" noinline", "").replace(" optnone", "");
    let o2 = ["-S", "-passes=default<O2>", "-o", "-"];
    let Some(r) = pipe("opt-19", &o2, &optimizable) else { return };
    let out = r.unwrap_or_else(|e| panic!("opt-19: {e}\n{ir}"));
    let body = |name: &str| {
        let start = out.find(&format!("@{name}()")).unwrap_or_else(|| panic!("{out}"));
        out[start..].split("\n}").next().unwrap_or_default().to_owned()
    };
    assert!(body("_Z7with_cpv").contains("store i32 1, ptr @g"), "{out}");
    assert!(!body("_Z7withoutv").contains("store"), "{out}");
}

/// [expr.cond]/5: a glvalue conditional is a bit-field if either operand
/// is one, so a store through `c ? s.p : s.q` is a read-modify-write of
/// the selected bit-field's storage unit (load, mask, or, store), chosen
/// by a `switch` on the selected operand, and never a plain store of the
/// whole `int` (spec/codegen.md "Glvalue conditionals of bit-fields").
/// clang 19 and 22 do not generate code for it, so `tests/codegen`
/// cannot hold it; found running GCC's C++ testsuite.
#[test]
fn bit_field_conditional_store_is_masked() {
    let src = "struct S { int p : 4; int q : 12; int w; } s;\n\
               void st(bool c, int v) { (c ? s.p : s.q) = v; }\n\
               void same(bool c, int v) { (c ? s.p : s.p) = v; }\n\
               void plain(bool c, int v) { (c ? s.w : s.w) = v; }\n";
    let ir = kiln_ir(src).unwrap_or_else(|e| panic!("kiln failed: {e}"));
    let body = |name: &str| {
        let start = ir.find(&format!("@{name}(")).unwrap_or_else(|| panic!("{ir}"));
        ir[start..].split("\n}").next().unwrap_or_default().to_owned()
    };
    let st = body("_Z2stbi");
    assert!(st.contains("switch i32 "), "{st}");
    // The `i16` unit: p is bits 0-3 (kept bits -16), q bits 4-15 (`shl`
    // by 4, kept bits 15); the one `i32` store spills the parameter.
    assert!(st.contains("and i16 %") && st.contains(", -16\n"), "{st}");
    assert!(st.contains(", 4095\n") && st.contains("shl i16 %"), "{st}");
    assert_eq!(st.matches("or i16 ").count(), 2, "{st}");
    assert_eq!(st.matches("store i16 ").count(), 2, "{st}");
    assert_eq!(st.matches("store i32 ").count(), 1, "{st}");
    // Operands with the same bit-field keep one access, without a switch.
    let same = body("_Z4samebi");
    assert!(!same.contains("switch") && same.contains("or i16 "), "{same}");
    // No bit-field: the pointer and one plain store, as before.
    let plain = body("_Z5plainbi");
    assert!(!plain.contains("switch") && !plain.contains(" and "), "{plain}");
    assert_eq!(plain.matches("store i32 ").count(), 2, "{plain}");
}

/// (name, mode, program).
const CASES: &[(&str, Mode, &str)] = &[
    ("int_lit_return", Exact, "int f() { return 42; }"),
    ("params_add", Exact, "int f(int a, int b) { return a + b; }"),
    ("land_if", Exact, "int f(int a, int b) { if (a && b) return a + b; return 0; }"),
    ("lor_value", Exact, "bool f(int a, int b) { return a < 0 || b > 3; }"),
    (
        "unsigned_arith",
        Exact,
        "unsigned f(unsigned a, unsigned b) { return a * b - a / b + a % b; }",
    ),
    ("signed_div_rem", Exact, "int f(int a, int b) { return a / b + a % b - (a * b); }"),
    ("shifts", Exact, "int f(int a, unsigned b) { return (a << 3) + (a >> b) + (int)(b >> 2); }"),
    ("bitops", Exact, "long f(long a, long b) { return (a & b) | (a ^ ~b); }"),
    (
        "compare_all",
        Exact,
        "int f(int a, unsigned b, double d) { return (a < 1) + (b > 2u) + (d <= 3.0) + (a >= 4) + (a == 5) + (d != 6.0); }",
    ),
    ("float_arith", Exact, "double f(double a, float b) { return a * b + (a - b) / -a; }"),
    (
        "conversions",
        Exact,
        "double f(char c, short s, long l, unsigned char u, float x) { int i = c; long m = s; unsigned k = l; i = u; x = l; i = x; return i + m + k + x; }",
    ),
    (
        "bool_conv",
        Exact,
        "bool f(int a, double d, int* p) { bool x = a; bool y = d; bool z = p; return x && y && z; }",
    ),
    ("bool_arith", Exact, "int f(bool a, bool b) { return a + b + !a; }"),
    ("locals_assign", Exact, "int f(int a) { int x; int y = a; x = y = 3; return x + y; }"),
    (
        "compound_assign",
        Exact,
        "int f(int a, double d) { a += 2; a -= 1; a *= 3; a /= 2; a %= 5; a <<= 1; a >>= 1; a &= 7; a |= 8; a ^= 1; d += a; a += d; return a; }",
    ),
    (
        "inc_dec",
        Exact,
        "int f(int a) { int b = a++; int c = ++a; int d = a--; int e = --a; return b + c + d + e; }",
    ),
    (
        "inc_dec_float_bool_ptr",
        Exact,
        "double f(double d, int* p) { d++; --d; p++; --p; return d + *p; }",
    ),
    ("unary", Exact, "int f(int a, double d) { return -a + +a + ~a + (int)-d + !a; }"),
    ("ternary_scalar", Exact, "int f(int a, int b) { return a > b ? a : b; }"),
    ("ternary_lvalue", Exact, "void f(int a, int b, int c) { (c ? a : b) = 5; }"),
    ("comma", Exact, "int f(int a, int b) { return (a++, b); }"),
    (
        "globals",
        Exact,
        "int g = 5; static int h; extern int e; int f() { h = g; return g + h + e; }",
    ),
    (
        "enumerators",
        Exact,
        "enum E { A, B = 5, C }; enum class F : char { X = 3 }; int f(E e) { F x = F::X; return e + B + C + (int)x; }",
    ),
    (
        "calls_direct",
        Exact,
        "int add(int a, int b); short sh(short s); int f(int x) { return add(x, 2) + sh((short)x); }",
    ),
    (
        "calls_defined",
        Exact,
        "static int sq(int a) { return a * a; } int f(int x) { return sq(x) + sq(3); }",
    ),
    ("calls_void", Exact, "void g(int); void h(); void f() { g(1); h(); }"),
    (
        "calls_noexcept",
        Exact,
        "void g(int) noexcept; int h() noexcept(true); int k(); int f() { g(1); return h() + k(); }",
    ),
    (
        "noexcept_operator",
        Exact,
        "int may(); int wont() noexcept; bool f() { return noexcept(may()); } bool g() { return noexcept(wont()); }",
    ),
    (
        "calls_variadic",
        Exact,
        "extern \"C\" int printf(const char*, ...); int f(float x, char c, short s) { return printf(\"%f %d %d\\n\", x, c, s); }",
    ),
    (
        "calls_fnptr",
        Exact,
        "int add(int a, int b) { return a + b; } int f(int (*p)(int, int)) { int (*q)(int, int) = add; return p(1, 2) + q(3, 4) + (*q)(5, 6); }",
    ),
    (
        "calls_struct_ret",
        Exact,
        "struct P { int x, y; }; struct Big { long a[5]; }; P mk(int a); Big mkbig(); int use(P* p, Big* b); int f(Big* b) { P p = mk(1); return use(&p, b) + mk(2).x + (int)mkbig().a[3]; }",
    ),
    ("ret_struct", Exact, "struct P { int x, y; }; P mk(int a); P f(int a) { return mk(a + 1); }"),
    (
        "ret_big_struct",
        Exact,
        "struct B { long a, b, c; }; B mkb(long); B g(long x) { return mkb(x); } long h() { B c = mkb(2); return c.a + mkb(1).b; }",
    ),
    (
        "pointers",
        Exact,
        "int f(int* p, int i) { int* q = p + i; q = q - 2; q += 1; return *q + p[i] + i[p] + (int)(q - p); }",
    ),
    ("ptr_compare", Exact, "bool f(int* p, int* q) { return p < q && p != nullptr && q; }"),
    (
        "addr_deref",
        Exact,
        "int f() { int x = 1; int* p = &x; *p = 2; int** pp = &p; return **pp; }",
    ),
    ("void_ptr", Exact, "void* f(void* p, char* c, long n) { c = (char*)p + n; return c; }"),
    (
        "ptr_int_casts",
        Exact,
        "long f(int* p) { long x = (long)p; int* q = (int*)x; return (long)q + reinterpret_cast<unsigned long>(p); }",
    ),
    (
        "arrays_local",
        Exact,
        "int f(int i) { int a[4]; a[0] = 1; a[i] = 2; int m[2][3]; m[1][i] = 3; return a[i] + m[1][2]; }",
    ),
    (
        "array_init_const",
        Exact,
        "int f(int i) { int a[4] = {1, 2, 3, 4}; int z[8] = {}; int s[2] = {7}; return a[i] + z[i] + s[i]; }",
    ),
    (
        "array_init_big_const",
        Exact,
        "int f(int i) { int a[16] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16}; int b[32] = {1}; return a[i] + b[i]; }",
    ),
    (
        "array_init_dynamic",
        Exact,
        "int f(int x) { int a[3] = {x, x + 1, 2}; int b[8] = {x}; return a[2] + b[7]; }",
    ),
    (
        "char_array_string",
        Exact,
        "int f(int i) { char s[] = \"hello\"; char t[10] = \"hi\"; const char* p = \"world\"; return s[i] + t[i] + p[i]; }",
    ),
    (
        "struct_member",
        Exact,
        "struct S { int a; double b; char c[3]; }; double f(S* p, int i) { S s; s.a = i; s.b = 2.0; p->c[1] = 'x'; return s.a + s.b + p->a + p->c[i]; }",
    ),
    (
        "struct_init",
        Exact,
        "struct S { int a; int b; long c; }; long f(int x) { S s = {1, 2, 3}; S t = {x, 2}; S u = {}; return s.c + t.a + u.b; }",
    ),
    (
        "struct_nested",
        Exact,
        "int x0(); struct In { short x; int y; }; struct Out { In i; In a[2]; char c; }; int f(Out* o) { Out p = {{1, 2}, {{3, 4}, {5, x0()}}, 'c'}; return o->i.y + o->a[1].x + p.a[0].y; }",
    ),
    (
        "struct_member_copy",
        Exact,
        "struct S { int a[5]; int n; }; void f(S* a, S* b) { a->n = b->n; a->a[2] = b->a[3]; S c; c.n = a->n; b->a[0] = c.n; }",
    ),
    (
        "unions",
        Exact,
        "union U { int i; float f; char c[8]; }; int f(float x) { U u; u.f = x; U v = {3}; return u.i + v.c[1]; }",
    ),
    (
        "bitfields",
        Exact,
        "struct B { unsigned a : 3; int b : 5; unsigned c : 9; }; int f(B* p, int x) { p->a = x; p->b = -1; p->c = p->c + 2; return p->a + p->b + p->c; }",
    ),
    // Deviation (kiln_sema): the compound-assignment computation type does
    // not promote a bit-field LHS narrower than int, so `c += 2` computes in
    // `unsigned` (`add`) where clang computes in `int` (`add nsw`).
    ("bitfields_compound", Exact, "struct B { unsigned c : 9; }; void f(B* p) { p->c += 2; }"),
    (
        "sizeof_alignof",
        Exact,
        "struct S { char c; double d; }; unsigned long f(int x) { return sizeof(int) + sizeof x + alignof(S) + sizeof(S[3]); }",
    ),
    (
        "string_literals",
        Exact,
        "const char* f(int i) { const char* a = \"abc\"; const char* b = \"abc\"; return i ? a : b; } const wchar_t* g() { return L\"wide\"; }",
    ),
    (
        "casts_named",
        Exact,
        "int f(double d, const int* p) { int* q = const_cast<int*>(p); return static_cast<int>(d) + *q + (int)d + int(d); }",
    ),
    ("nullptr_lit", Exact, "int* f(bool b) { int* p = nullptr; if (b) p = 0; return p; }"),
    (
        "constexpr_fold",
        Exact,
        "constexpr int sq(int x) { return x * x; } int f() { constexpr int a = sq(4); const int b = 3; int arr[b] = {}; return a + b + arr[0]; }",
    ),
    (
        "static_local",
        Exact,
        "int f() { static int n = 3; static const int k = 10; return ++n + k; }",
    ),
    (
        "static_local_discriminators",
        Exact,
        "int f() { int r = 0; { static int s = 1; r += s; } { static int s = 2; r += s; } { static int s = 3; r += s; } { static int s = 4; r += s; } { static int s = 5; r += s; } { static int s = 6; r += s; } { static int s = 7; r += s; } { static int s = 8; r += s; } { static int s = 9; r += s; } { static int s = 10; r += s; } { static int s = 11; r += s; } { static int s = 12; r += s; } { static int s = 13; r += s; } return r; }",
    ),
    (
        "if_else_chain",
        Exact,
        "int f(int a) { if (a < 0) return -1; else if (a == 0) return 0; else { a = a * 2; } return a; }",
    ),
    (
        "if_constexpr_true",
        Exact,
        "int f(int a) { if constexpr (sizeof(int) == 4) { return a + 1; } else { return a - 1; } }",
    ),
    (
        "if_constexpr_false",
        Exact,
        "int f(int a) { if constexpr (sizeof(int) == 8) { a = a * 3; } else { a = a - 1; } return a; }",
    ),
    (
        "if_consteval",
        Exact,
        "int f(int a) { if consteval { return 1; } else { return a; } } int g(int a) { if !consteval { a += 2; } return a; }",
    ),
    (
        "if_init",
        Exact,
        "int f(int a) { if (int b = a * 2; b > 4) return b; if (sizeof(int) == 4) return 1; else return 2; }",
    ),
    ("while_loop", Exact, "int f(int n) { int s = 0; while (n > 0) { s += n; n--; } return s; }"),
    ("do_while", Exact, "int f(int n) { int s = 0; do { s += n; } while (--n); return s; }"),
    (
        "for_loop",
        Exact,
        "int f(int n) { int s = 0; for (int i = 0; i < n; ++i) { if (i == 3) continue; if (i == 7) break; s += i; } return s; }",
    ),
    (
        "for_infinite",
        Exact,
        "int f(int n) { for (;;) { if (n > 10) break; n++; } while (1) { if (n) return n; } }",
    ),
    (
        "nested_loops",
        Exact,
        "int f(int n) { int s = 0; for (int i = 0; i < n; i++) for (int j = 0; j < i; j++) { if (j == 2) break; s += j; } return s; }",
    ),
    (
        "switch_basic",
        Exact,
        "int f(int x) { switch (x) { case 1: return 10; case 2: case 3: x += 1; break; default: x = 0; } return x; }",
    ),
    (
        "switch_fallthrough",
        Exact,
        "int f(int x) { int r = 0; switch (x) { case 0: r++; case 5: r += 2; break; case 9: { r = 9; break; } } return r; }",
    ),
    (
        "switch_char_enum",
        Exact,
        "enum E { A, B, C }; int f(E e, char c) { switch (e) { case A: return 1; case C: break; } switch (c) { case 'a': return 2; default: return 3; } }",
    ),
    (
        "goto_labels",
        Exact,
        "int f(int n) { int i = 0; top: if (i >= n) goto out; i++; goto top; out: return i; }",
    ),
    (
        "null_and_static_assert",
        Exact,
        "int f(int a) { ; static_assert(sizeof(a) == 4); {} ;; return a; }",
    ),
    ("void_return_falloff", Exact, "void g(int*); void f(int* p) { if (!p) return; g(p); }"),
    ("main_fn", Exact, "int main() { int x = 3; return x - 3; }"),
    ("main_no_return", Exact, "int puts(const char*); int main() { puts(\"hi\"); }"),
    // GNU asm labels replace the linkage name; ELF adds no `\01` marker,
    // a written one is kept (clang `MangleContext::mangleName`).
    (
        "asm_labels",
        Exact,
        "extern \"C\" int foo(int) __asm__(\"\" \"bar\"); int baz(int) asm(\"qux\"); extern int gv asm(\"my_gv\"); int gv2 __asm(\"\\01raw_name\") = 3; int baz(int x) { return x; } static int sfn() asm(\"static_label\"); static int sfn() { return 1; } int f() { static int s asm(\"ss\") = 4; return foo(1) + baz(2) + gv + gv2 + sfn() + s; }",
    ),
    (
        "asm_label_redecl",
        Exact,
        "int f3(); int f3() asm(\"ok3\"); extern int v; extern int v asm(\"vl\"); int v = 2; int f() { return f3() + v; }",
    ),
    // `__builtin_is_constant_evaluated()` is true in constant
    // initializers (static storage, `const` integral locals) and false at
    // run time and in trial folds of other initializers.
    (
        "is_constant_evaluated",
        Exact,
        "constexpr int f() { return __builtin_is_constant_evaluated() ? 1 : 2; } bool b() { return __builtin_is_constant_evaluated(); } int g = f(); int arr[2] = {f(), 3}; struct S { int a, b; }; S gs = {f(), 4}; int h() { int x = f(); const int y = f(); int a[2] = {f(), 5}; const int ca[2] = {f(), 6}; S s = {f(), 7}; static int st = f(); const long l = f(); const volatile int v = f(); if (__builtin_is_constant_evaluated()) return 0; return x + y + a[0] + ca[0] + s.a + st + l + v; }",
    ),
    // A memoized caller's result depends on the evaluation context.
    (
        "is_constant_evaluated_memo",
        Exact,
        "constexpr int f0() { return __builtin_is_constant_evaluated() ? 1 : 2; } constexpr int f1(int n) { return f0() * 10 + n; } int h() { int a[2] = {f1(1), 0}; return a[0]; } int g = f1(1); int k() { int b[2] = {f1(1), 0}; return b[0]; }",
    ),
    (
        "fn_returning_ptr_to_array",
        Exact,
        "int a[3][4]; int (*f(int i))[4] { return &a[i]; } int g(int i, int j) { return a[i][j] + f(i)[0][j]; }",
    ),
    (
        "long_double_and_i128",
        Exact,
        "long double f(long double x, __int128 y) { return x * 2 + (long double)(y >> 3); }",
    ),
    (
        "char_literals",
        Exact,
        "int f() { char c = 'a'; wchar_t w = L'b'; char16_t u = u'c'; char32_t U = U'd'; return c + w + u + U; }",
    ),
    (
        "ignored_exprs",
        Exact,
        "int g(); void f(int a, int* p) { a; (void)a; g(); a + 1; *p; (void)g(); }",
    ),
    // [expr.new], [expr.delete] (WP-061a).
    (
        "new_scalar",
        Exact,
        "int* f() { return new int(7); } double* g() { return new double{}; } void h(int* p) { delete p; }",
    ),
    (
        "new_array_dynamic",
        Exact,
        "long* f(int n) { return new long[n]{1, 2, 3}; } void g(long* p) { delete[] p; }",
    ),
    (
        "new_array_constant",
        Exact,
        "short* f() { return new short[4]{9}; } char* g() { return new char[-1 + 3]; }",
    ),
    (
        "new_array_multidim",
        Exact,
        "int (*f(unsigned n))[2][3] { return new int[n][2][3]{{{1}}, {}}; } void g(int (*p)[3]) { delete[] p; }",
    ),
    (
        "new_placement",
        Exact,
        "inline void* operator new(unsigned long, void* p) noexcept { return p; } struct B { int v[4]; }; B b; int* f() { return new (&b.v[1]) int(5); } int* g(int* q) { return new (q) int{}; }",
    ),
    (
        "new_in_conditional",
        Exact,
        "int* f(bool c, int n) { return c ? new int[n] : nullptr; } bool g(bool c) { return c && new int(1); } int* h(bool c, int x) { return c ? new int(x) : nullptr; }",
    ),
    (
        "new_overaligned",
        Exact,
        "struct alignas(64) L { char c[64]; }; L* f() { return new L{}; } L* g(int n) { return new L[n]{}; } void h(L* p) { delete p; } void k(L* p) { delete[] p; }",
    ),
];

/// [stmt.expand] (P1306R5): an expansion statement lowers to one block
/// per element, in order, with no back-edge; `break` leaves all of them
/// and `continue` ends the current one (spec/codegen.md "Expansion
/// statements"). `FileCheck` is not installed: the order and the branch
/// structure are checked on the IR text.
#[test]
fn expansion_statement_lowers_in_order() {
    let src = "void g(int);\n\
               void f(int n) {\n\
                 template for (constexpr int x : {1, 2, 3}) {\n\
                   if (x == n) continue;\n\
                   if (n < 0) break;\n\
                   g(x);\n\
                 }\n\
               }\n";
    let ir = kiln_ir(src).expect("lowers");
    let body = &ir[ir.find("define dso_local void @_Z1fi").expect("f")..];
    let body = &body[..body.find("\n}\n").expect("end of f")];
    let calls: Vec<usize> = (1..=3)
        .map(|i| body.find(&format!("call void @_Z1gi(i32 noundef {i})")).expect("g(i)"))
        .collect();
    assert!(calls[0] < calls[1] && calls[1] < calls[2], "{body}");
    // No label is branched to from below it: the expansions are straight
    // line code joined by forward branches.
    let labels: Vec<(String, usize)> = body
        .lines()
        .scan(0, |off, l| {
            let at = *off;
            *off += l.len() + 1;
            Some((l, at))
        })
        .filter_map(|(l, at)| {
            l.split_once(':').filter(|(n, _)| !n.contains(' ')).map(|(n, _)| (n.to_owned(), at))
        })
        .collect();
    for (name, at) in &labels {
        let target = format!("label %{name}");
        let mut from = 0;
        while let Some(i) = body[from..].find(&target) {
            assert!(from + i < *at, "back-edge to %{name}\n{body}");
            from += i + target.len();
        }
    }
    if let Some(r) = opt(&ir) {
        r.unwrap_or_else(|e| panic!("opt: {e}\n{ir}"));
    }
}

/// An x86-64 `interrupt` handler whose frame pointee is a class never
/// defined (WP-1833): clang 22 and 19 give its `byval` an opaque struct
/// type, which LLVM's verifier rejects ("Attribute 'byval' does not
/// support unsized types!"), so kiln uses `i8`, as for `void *`
/// (spec/codegen.md "Deviations"); the IR verifies and LLVM's x86
/// backend lowers it (`CC_X86_Intr` does not read the size).
#[test]
fn x86_interrupt_incomplete_frame_is_i8() {
    let src = "struct frame;\n\
               __attribute__((interrupt)) void isr(frame *) {}\n\
               __attribute__((interrupt)) void err(frame *, unsigned long) {}\n";
    for (major, compat) in [(19, 19), (22, 22)] {
        let ir = kiln_ir_arch(src, Arch::X86_64, major, compat).expect("lowers");
        assert!(ir.contains("x86_intrcc void @_Z3isrP5frame(ptr noundef byval(i8) %0)"), "{ir}");
        assert!(ir.contains("x86_intrcc void @_Z3errP5framem(ptr noundef byval(i8) %0"), "{ir}");
        assert!(!ir.contains("type opaque"), "{ir}");
        let verify = ["-S", "-passes=verify", "-o", "-"];
        if let Some(r) = pipe(&format!("opt-{major}"), &verify, &ir) {
            r.unwrap_or_else(|e| panic!("opt-{major}: {e}\n{ir}"));
        }
        let llc = ["-mtriple=x86_64-unknown-linux-gnu", "-filetype=asm", "-o", "-"];
        if let Some(r) = pipe(&format!("llc-{major}"), &llc, &ir) {
            r.unwrap_or_else(|e| panic!("llc-{major}: {e}\n{ir}"));
        }
    }
}
