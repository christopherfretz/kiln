//! The unit symbols (spec/abi.md "Unit symbols", WP-6773, WP-6791):
//! `kiln_abi::unit_symbols` names what the compilers name.
//!
//! The differential half compiles each program of [`CASES`] with
//! `clang++-19`, `clang++-22` and `g++` 13, 14 and 16, at `-O0`, reads the
//! object with `nm` and compares both ways: every `Ok` name is a symbol of
//! the object, byte for byte, and every symbol of a computed role is an
//! `Ok` name, but for those a case lists. [`PROGRAMS`] are more programs of
//! this kind for `g++` only, and [`DIVERGENCES`] the forms it is known to
//! name otherwise, with both names. A compiler that is missing is
//! counted and reported; `KILN_REQUIRE_LLVM=1` makes a missing `clang++`
//! a failure. `KILN_GCC` names one more `g++`.
//!
//! `KILN_UNIT_SYMBOLS_DUMP=1` prints the rows of every case.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{
    AbiFlags, Compiler, Family, Reason, Role, Subject, SymbolName, UnitSymbol, unit_symbols,
};
use kiln_abi::{Arch, Target};
use kiln_ast::Ast;
use kiln_ast::decl::DeclFlags;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// A program and what the accessor may leave out for it.
struct Case {
    name: &'static str,
    src: &'static str,
    /// Names of declared functions the program does not use.
    idle: &'static [&'static str],
    /// Symbols of clang's object that answer a Reason.
    clang: &'static [&'static str],
    /// The same for g++.
    gnu: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        name: "functions",
        src: "
int sink(int);
namespace n { inline namespace v { struct S { int f(int) const; static int s(S&&); S& operator+=(const S&); int q; }; } enum class E { a }; }
int n::S::f(int x) const { return sink(x); }
int n::S::s(S&& x) { return x.q; }
n::S& n::S::operator+=(const S& o) { q += o.q; return *this; }
extern \"C\" int plain(int x) { return x; }
extern \"C\" { namespace n { int also(const char* p) { return *p; } } }
int over(unsigned long long, const volatile int*, n::E, n::S&, char8_t, long double, decltype(nullptr)) { return 1; }
template <class T, class U> T conv(U u, const T* p) { return p ? *p : T(u); }
template <class T> struct Box { T v; T get() const { return v; } template <class U> U as() const { return U(v); } };
template struct Box<long>;
template <> int conv<int, char>(char c, const int*) { return c; }
int labelled(int) asm(\"my.label$1\");
int labelled(int x) { return x; }
int gv = 3; namespace n { int gw = 4; extern const int gc = 5; }
inline int iv = sink(1);
template <class T> T vt = T(sink(2));
int use(n::S& s) {
  return conv<long>(3, (long*)nullptr) + conv<n::S*>(0, (n::S**)nullptr)->q + Box<int>{3}.get() + Box<Box<int>>{{4}}.get().v
    + Box<int>{5}.as<char>() + iv + vt<int> + vt<unsigned>;
}
",
        idle: &[
            "_ZN3BoxIiE{C1,C2,C5}EOS0_",
            "_ZN3BoxIiE{C1,C2,C5}ERKS0_",
            "_ZN3BoxIiE{C1,C2,C5,D1,D2,D5}Ev",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "structors",
        src: "
int sink(int);
struct V0 { int q; };
struct S { S(); S(int); virtual ~S(); int g; };
S::S() : g(1) {} S::S(int x) : g(x) {} S::~S() {}
struct I { I() { sink(1); } ~I() { sink(2); } };
struct VB : virtual V0 { VB(); ~VB(); }; VB::VB() {} VB::~VB() {}
template <class T> struct B { B() {} B(T*) {} ~B() {} int v; };
template struct B<int>;
template <class T> struct BV : virtual V0 { BV() {} ~BV() {} };
template struct BV<int>;
struct Abs { Abs(); virtual ~Abs(); virtual void p() = 0; int v; };
Abs::Abs() {} Abs::~Abs() {}
struct Der : Abs, I { Der(); ~Der(); void p() override; }; Der::Der() {} Der::~Der() {} void Der::p() {}
int use() { I i; B<long> a, b(nullptr); return a.v + b.v; }
",
        idle: &[
            "_ZN1BIlEC1EPl",
            "_ZN1BIlE{C1,C2,C5}ERKS0_",
            "_ZN1BIlE{C1,D1}Ev",
            "_ZN1I{C1,C2,C5}ERKS_",
            "_ZN1I{C1,D1}Ev",
            "_ZN1IaSERKS_",
            "_ZN1S{C1,C2,C5}ERKS_",
            "_ZN1SaSERKS_",
            "_ZN2BVIiEaSERKS0_",
            "_ZN2V0{C1,C2,C5}EOS_",
            "_ZN2V0{C1,C2,C5}ERKS_",
            "_ZN2V0{C1,C2,C5,D1,D2,D5}Ev",
            "_ZN2V0aSEOS_",
            "_ZN2V0aSERKS_",
            "_ZN2VB{C1,C2}ERKS_",
            "_ZN2VBaSERKS_",
            "_ZN3Abs{C1,C2,C5}ERKS_",
            "_ZN3Abs1pEv",
            "_ZN3AbsaSERKS_",
            "_ZN3Der{C1,C2,C5}ERKS_",
            "_ZN3DeraSERKS_",
            "_ZdaPv",
            "_ZdaPvSt11align_val_t",
            "_ZdaPvm",
            "_ZdaPvmSt11align_val_t",
            "_ZdlPv",
            "_ZdlPvSt11align_val_t",
            "_ZdlPvmSt11align_val_t",
            "_Znam",
            "_ZnamSt11align_val_t",
            "_Znwm",
            "_ZnwmSt11align_val_t",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "statics",
        src: "
int sink(int);
struct D { D(); ~D(); int v; };
namespace hx { inline const char& digit(unsigned x) { static const char LUT[] = \"0123456789abcdef\"; return LUT[x]; } }
inline int f1(int n) { int x = n; { static int x = sink(n); n += x; } return n + x; }
inline int f2(int n) { { extern int x; n += x; } { static int x = sink(n); n += x; } return n; }
inline int f3(int n) { struct x { int q; }; { static int x = sink(n); n += x; } return n; }
inline int two(int n) { { static int x = sink(n); n += x; } { static int x = sink(n); n += x; } { static D x; n += x.v; } return n; }
inline int branch(int n) { if (n) { static int x = sink(n); n += x; } else { static int x = sink(n+1); n += x; } return n; }
inline int tls(int n) { static thread_local int x = sink(n); return x; }
int outer(int n) { static int a = sink(n); static D d; static int z; return a + d.v + ++z; }
struct K { int g(int n) { static int x = sink(n); return x; } K(int n) { static int x = sink(n); v = x; } ~K() { static int y = sink(1); v = y; } int v; };
extern \"C\" inline int cf(int n) { static int z = sink(n); static int w = 3; return z + ++w; }
template <class T> T ft(T a) { static T s = sink(a); static D d; return s + d.v; }
template <class T> struct B { T f(T a) { static T s = sink(a); return s; } };
int use(int n) { K k(n); return hx::digit(n)+f1(n)+f2(n)+f3(n)+two(n)+branch(n)+tls(n)+outer(n)+k.g(n)+cf(n)+ft(n)+ft(2L)+B<int>().f(n)+k.v; }
",
        idle: &[
            "_ZN1BIiE{C1,C2,C5}Ev",
            "_ZN1D{C2,D2}Ev",
            "_ZN1K{C1,C2,C5}ERKS_",
            "_ZN1KC1Ei",
            "_ZN1KD1Ev",
        ],
        clang: &[
            "_ZZ6branchiE1x",
            "_ZGVZ6branchiE1x",
            "_ZZ6branchiE1x_0",
            "_ZGVZ6branchiE1x_0",
        ],
        gnu: &[
            "_ZZ6branchiE1x",
            "_ZGVZ6branchiE1x",
            "_ZZ6branchiE1x_0",
            "_ZGVZ6branchiE1x_0",
            "_ZZN1KC4EiE1x",
            "_ZGVZN1KC4EiE1x",
            "_ZZN1KD4EvE1y",
            "_ZGVZN1KD4EvE1y",
        ],
    },
    Case {
        name: "thread locals",
        src: "
int sink(int);
struct D { D(); ~D(); int v; };
struct S { static thread_local D tl; static inline thread_local int ti = sink(4); };
thread_local D S::tl;
thread_local int dyn = sink(1);
static thread_local int own = sink(2);
inline thread_local int inl = sink(3);
extern thread_local int ext;
namespace n { extern thread_local D cls; extern thread_local constinit int fixed; }
thread_local int constant = 5; thread_local constinit int constinit_ = 6;
static thread_local int own_constant = 7;
template <class T> thread_local T vt = T(sink(6));
int use() { return S::tl.v + S::ti + dyn + own + inl + ext + n::cls.v + n::fixed + constant + constinit_ + own_constant + vt<int>; }
",
        idle: &[
            "_ZN1DC2Ev",
            "_ZN1DD2Ev",
        ],
        clang: &[],
        gnu: &[],
    },
    // The guard and the TLS functions of a variable with C language linkage:
    // g++ writes the namespace into them, clang does not.
    Case {
        name: "C linkage",
        src: "
int sink(int);
struct D { D(int); ~D(); int v; };
extern \"C\" thread_local int gt; thread_local int gt = sink(1);
extern \"C\" inline int gv = sink(2);
extern \"C\" { extern thread_local D gx; inline int f() { extern thread_local int lt; return lt; } }
namespace n { extern \"C\" thread_local int t; thread_local int t = sink(1); extern \"C\" inline int v = sink(2); extern \"C\" thread_local D c; thread_local D c = D(1); }
extern \"C\" { namespace n { extern thread_local D x; } }
int use() { return gt + gv + gx.v + f() + n::t + n::v + n::c.v + n::x.v; }
",
        idle: &[
            "_ZN1D{C1,C2,C5}ERKS_",
            "_ZN1DC2Ei",
            "_ZN1DD2Ev",
        ],
        clang: &[],
        gnu: &[
            "_ZGVN1n1vE",
            "_ZTHN1n1cE",
            "_ZTHN1n1tE",
            "_ZTHN1n1xE",
            "_ZTWN1n1cE",
            "_ZTWN1n1tE",
            "_ZTWN1n1xE",
        ],
    },
    Case {
        name: "closures",
        src: "
int sink(int);
template <class F> int apply(F f) { return f(1); }
int outer() { auto a = [](int x) { return sink(x + 1); }; return a(2) + apply([](int z) { return sink(z); }); }
int late(int y) { auto a = [y](int x) { return sink(x + y); }; auto b = [y](int x) { return sink(x * y); }; return b(1) + a(2); }
inline int in(int n) { return [](int m) { static int x = sink(m); return x; }(n); }
struct M { int v = [](int q) { return sink(q); }(3); };
template <class T> int gen(T t) { return apply([](T u) { return sink(int(u)); }) + int(t); }
int generic() { auto a = [](int x) { return sink(x); }; int r = a(1); auto b = [](auto x) { return sink(x); }; return r + b(2); }
int use() { M m; return generic() + outer() + late(1) + in(2) + m.v + gen(3); }
",
        idle: &[
            "_ZN1M{D1,D2,D5}Ev",
            "_ZZ2iniENUliE_{D1,D2,D5}Ev",
            "_ZZ3genIiEiT_ENUliE_{D1,D2,D5}Ev",
        ],
        clang: &[
            "_ZZ7genericvENK3$_0clIiEEDaT_",
            "_ZZ7genericvENK3$_1clEi",
            "_ZZ4lateiENK3$_0clEi",
            "_ZZ4lateiENK3$_1clEi",
        ],
        gnu: &[
            "_Z5applyIZ5outervEUliE0_EiT_",
            "_ZNK1M1vMUliE_clEi",
            "_ZZ7genericvENKUlT_E_clIiEEDaS_",
            "_ZZ7genericvENKUliE_clEi",
            "_ZZ4lateiENKUliE0_clEi",
            "_ZZ4lateiENKUliE_clEi",
            "_ZZ5outervENKUliE0_clEi",
            "_ZZ5outervENKUliE_clEi",
        ],
    },
];

fn parse(src: &str, level: u32) -> ParsedTu {
    parse_with(src, level, true)
}

fn parse_with(src: &str, level: u32, static_init_facts: bool) -> ParsedTu {
    try_parse(src, level, static_init_facts).unwrap_or_else(|e| panic!("{e:?} in {src}"))
}

fn try_parse(src: &str, level: u32, static_init_facts: bool) -> Result<ParsedTu, Vec<String>> {
    let opts = ParseOptions { clang_compat: level, static_init_facts, ..ParseOptions::default() };
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errors: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if errors.is_empty() { Ok(tu) } else { Err(errors) }
}

fn text(n: &SymbolName) -> String {
    n.as_bytes().escape_ascii().to_string()
}

/// The names that must be symbols: not those of the functions the compiler
/// declares by itself, which are emitted when they are used.
fn declared_names(ast: &Ast, rows: &[UnitSymbol]) -> BTreeSet<String> {
    let implicit =
        |s: Subject| matches!(s, Subject::Decl(d) if ast.decls.get(d).has(DeclFlags::IMPLICIT));
    rows.iter()
        .filter(|(s, _, _)| !implicit(*s))
        .filter_map(|(_, _, n)| n.as_ref().ok().map(text))
        .collect()
}

/// The level a unit is parsed at to ask for `compiler`.
fn level_of(compiler: Compiler) -> u32 {
    if compiler.family == Family::Clang { compiler.version } else { 22 }
}

fn ok_names(rows: &[UnitSymbol]) -> BTreeSet<String> {
    rows.iter().filter_map(|(_, _, n)| n.as_ref().ok().map(text)).collect()
}

/// A real compiler: the command, and what it is.
struct Real {
    command: String,
    compiler: Compiler,
}

/// The installed compilers, and the names of the missing ones.
fn compilers() -> (Vec<Real>, Vec<String>) {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for v in [19, 22] {
        let command = format!("clang++-{v}");
        let found =
            Command::new(&command).arg("--version").output().is_ok_and(|o| o.status.success());
        assert!(
            found || std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
            "KILN_REQUIRE_LLVM=1 but {command} is missing"
        );
        if found {
            out.push(Real { command, compiler: Compiler::clang(v) });
        } else {
            missing.push(command);
        }
    }
    let named = std::env::var("KILN_GCC").ok();
    for v in [13, 14, 16] {
        let found = [Some(format!("g++-{v}")), named.clone()].into_iter().flatten().find(|c| {
            let ask = |flag: &str| {
                let o = Command::new(c).arg(flag).output().ok()?;
                Some(String::from_utf8_lossy(&o.stdout).trim().to_owned())
            };
            ask("-dumpversion").is_some_and(|s| s.split('.').next() == Some(&v.to_string()))
                && ask("-dumpmachine")
                    .is_some_and(|m| m.starts_with("x86_64") && m.contains("linux"))
        });
        match found {
            Some(command) => out.push(Real { command, compiler: Compiler::gnu(v) }),
            None => missing.push(format!("g++-{v}")),
        }
    }
    (out, missing)
}

/// The symbols of the object `real` makes of `src`, as `nm` lists them.
fn nm(real: &Real, name: &str, src: &str) -> BTreeSet<String> {
    try_nm(real, name, src).unwrap_or_else(|e| panic!("{}: {e}", real.command))
}

/// [`nm`], or what the compiler says against the program.
fn try_nm(real: &Real, name: &str, src: &str) -> Result<BTreeSet<String>, String> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unit_symbols");
    std::fs::create_dir_all(&dir).expect("create the directory");
    let stem = format!(
        "{}-{:?}{}-{}",
        name.replace(' ', "-"),
        real.compiler.family,
        real.compiler.version,
        std::process::id()
    );
    let (cpp, o) = (dir.join(format!("{stem}.cpp")), dir.join(format!("{stem}.o")));
    std::fs::write(&cpp, src).expect("write the program");
    let mut c = Command::new(&real.command);
    c.args(["-c", "-O0", "-w", "-o"]).arg(&o).arg(&cpp);
    match real.compiler.family {
        Family::Clang => c.args(["-std=c++26", "--target=x86_64-unknown-linux-gnu"]),
        Family::Gnu => c.arg("-std=c++23"),
    };
    let out = c.output().expect("run the compiler");
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let out = Command::new("nm").arg(&o).output().expect("run nm");
    assert!(out.status.success(), "nm: {}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&o);
    // `<address or blanks> <type> <name>`.
    Ok(out
        .stdout
        .split(|&b| b == b'\n')
        .filter_map(|l| Some(l.get(19..)?.escape_ascii().to_string()))
        .collect())
}

/// Whether `n` is a symbol of a role that is computed: neither a table, a
/// type descriptor, a thunk, a temporary nor the compiler's own (`_Z41`:
/// `__static_initialization_and_destruction_0`).
fn in_scope(n: &str) -> bool {
    const OTHER: [&str; 11] =
        ["_ZTV", "_ZTT", "_ZTI", "_ZTS", "_ZTC", "_ZTh", "_ZTv", "_ZTc", "_ZGR", "_ZTA", "_Z41"];
    n.starts_with("_Z") && !OTHER.iter().any(|p| n.starts_with(p))
        // The runtime's and the allocation functions, which have no
        // declaration of the program.
        && !matches!(n, "_Znwm" | "_ZdlPvm" | "_ZdlPv" | "_ZSt9terminatev")
}

/// The names an idle list has: `_ZN1A{C1,D1}Ev` are two.
fn listed(list: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in list.iter().flat_map(|l| l.split_whitespace()) {
        match n.split_once('{').and_then(|(a, r)| Some((a, r.split_once('}')?))) {
            Some((before, (each, after))) => {
                out.extend(each.split(',').map(|e| format!("{before}{e}{after}")));
            }
            None => {
                out.insert(n.to_owned());
            }
        }
    }
    out
}

/// Compares the `Ok` names of `rows` with the symbols of an object, both
/// ways. Those of `must` are there unless they are idle.
fn disagreements(
    who: &str,
    must: &BTreeSet<String>,
    rows: &[UnitSymbol],
    symbols: &BTreeSet<String>,
    idle: &[&str],
    unanswered: &[&str],
    bad: &mut Vec<String>,
) {
    let idle = listed(idle);
    for n in must.difference(symbols) {
        if !idle.contains(n) {
            bad.push(format!("{who}: Ok {n} is no symbol"));
        }
    }
    let names = ok_names(rows);
    let expected: BTreeSet<String> = unanswered.iter().map(|&s| s.to_owned()).collect();
    let got: BTreeSet<String> =
        symbols.difference(&names).filter(|n| in_scope(n)).cloned().collect();
    for n in got.symmetric_difference(&expected) {
        let what = if got.contains(n) { "is not named" } else { "is listed, but named" };
        bad.push(format!("{who}: {n} {what}"));
    }
}

#[test]
fn every_name_is_the_real_compilers() {
    let dump = std::env::var_os("KILN_UNIT_SYMBOLS_DUMP").is_some();
    let (real, missing) = compilers();
    let mut compared = 0usize;
    let mut bad = Vec::new();
    for r in &real {
        for case in CASES {
            let unanswered = match r.compiler.family {
                Family::Clang => case.clang,
                Family::Gnu => case.gnu,
            };
            let tu = parse(case.src, level_of(r.compiler));
            let rows = unit_symbols(&tu.ast, r.compiler);
            if dump {
                eprintln!("== {} {}", r.command, case.name);
                for (_, role, n) in &rows {
                    eprintln!("  {role:?}: {n:?}");
                }
            }
            compared += ok_names(&rows).len();
            let who = format!("{} {}", r.command, case.name);
            let symbols = nm(r, case.name, case.src);
            let must = match r.compiler.family {
                Family::Clang => declared_names(&tu.ast, &rows),
                Family::Gnu => ok_names(&rows),
            };
            disagreements(&who, &must, &rows, &symbols, case.idle, unanswered, &mut bad);
        }
    }
    eprintln!(
        "unit symbols: {compared} names compared with {:?}; {} missing: {missing:?}",
        real.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(),
        missing.len()
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The names of the guards and TLS functions `rows` say there is no symbol
/// for, of the variables whose own name they give.
fn derived_names(rows: &[UnitSymbol]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (subject, role, answer) in rows {
        let prefix = match role {
            Role::Guard => "_ZGV",
            Role::TlsWrapper => "_ZTW",
            Role::TlsInit => "_ZTH",
            _ => continue,
        };
        if *answer != Err(Reason::NoSymbol) {
            continue;
        }
        let own = rows
            .iter()
            .find(|(s, r, _)| s == subject && matches!(r, Role::Declaration | Role::StaticLocal));
        if let Some((_, _, Ok(own))) = own {
            let own = text(own);
            out.insert(match own.strip_prefix("_Z") {
                Some(rest) => format!("{prefix}{rest}"),
                None => format!("{prefix}{}{own}", own.len()),
            });
        }
    }
    out
}

/// The programs of the forms `Ok` is given for with g++, each with
/// variations. The comments at the end of a program list
/// `idle`: names g++ makes no symbol for, implicit members included, and
/// `left`: symbols of g++ 13's object that answer a Reason.
const PROGRAMS: &[(&str, &str)] = &[
    ("alias_arguments", include_str!("unit_symbols/alias_arguments.cpp")),
    ("alias_forms", include_str!("unit_symbols/alias_forms.cpp")),
    ("aliases", include_str!("unit_symbols/aliases.cpp")),
    ("conversions", include_str!("unit_symbols/conversions.cpp")),
    ("guards", include_str!("unit_symbols/guards.cpp")),
    ("inherited", include_str!("unit_symbols/inherited.cpp")),
    ("internal", include_str!("unit_symbols/internal.cpp")),
    ("constant_templates", include_str!("unit_symbols/constant_templates.cpp")),
    ("local_tags", include_str!("unit_symbols/local_tags.cpp")),
    ("locals", include_str!("unit_symbols/locals.cpp")),
    ("member_closures", include_str!("unit_symbols/member_closures.cpp")),
    ("members", include_str!("unit_symbols/members.cpp")),
    ("more_internal", include_str!("unit_symbols/more_internal.cpp")),
    ("more_tags", include_str!("unit_symbols/more_tags.cpp")),
    ("objects", include_str!("unit_symbols/objects.cpp")),
    ("packs", include_str!("unit_symbols/packs.cpp")),
    ("parts", include_str!("unit_symbols/parts.cpp")),
    ("tagged_statics", include_str!("unit_symbols/tagged_statics.cpp")),
    ("tagged_members", include_str!("unit_symbols/tagged_members.cpp")),
    ("float_types", include_str!("unit_symbols/float_types.cpp")),
    ("deduced", include_str!("unit_symbols/deduced.cpp")),
    ("deduced_members", include_str!("unit_symbols/deduced_members.cpp")),
    ("deduced_scopes", include_str!("unit_symbols/deduced_scopes.cpp")),
    ("tags", include_str!("unit_symbols/tags.cpp")),
    ("templates", include_str!("unit_symbols/templates.cpp")),
    ("types", include_str!("unit_symbols/types.cpp")),
    ("unnamed", include_str!("unit_symbols/unnamed.cpp")),
    ("value_types", include_str!("unit_symbols/value_types.cpp")),
    ("values", include_str!("unit_symbols/values.cpp")),
    ("array_initializers", include_str!("unit_symbols/array_initializers.cpp")),
    ("attributes", include_str!("unit_symbols/attributes.cpp")),
    ("c_locals", include_str!("unit_symbols/c_locals.cpp")),
    ("clang_attributes", include_str!("unit_symbols/clang_attributes.cpp")),
    ("doubtful_tags", include_str!("unit_symbols/doubtful_tags.cpp")),
    ("edges", include_str!("unit_symbols/edges.cpp")),
    ("initializers", include_str!("unit_symbols/initializers.cpp")),
    ("plain_forms", include_str!("unit_symbols/plain_forms.cpp")),
    ("register_parameters", include_str!("unit_symbols/register_parameters.cpp")),
    ("scoped_values", include_str!("unit_symbols/scoped_values.cpp")),
    ("tag_edges", include_str!("unit_symbols/tag_edges.cpp")),
    ("tag_places", include_str!("unit_symbols/tag_places.cpp")),
    ("tag_scopes", include_str!("unit_symbols/tag_scopes.cpp")),
    ("type_attributes", include_str!("unit_symbols/type_attributes.cpp")),
    ("closure_bodies", include_str!("unit_symbols/closure_bodies.cpp")),
    ("closure_members", include_str!("unit_symbols/closure_members.cpp")),
    ("closure_places", include_str!("unit_symbols/closure_places.cpp")),
    ("closure_variables", include_str!("unit_symbols/closure_variables.cpp")),
    ("implicit_members", include_str!("unit_symbols/implicit_members.cpp")),
    ("inherited_members", include_str!("unit_symbols/inherited_members.cpp")),
    ("inherited_tags", include_str!("unit_symbols/inherited_tags.cpp")),
    ("reference_guards", include_str!("unit_symbols/reference_guards.cpp")),
    ("tag_paths", include_str!("unit_symbols/tag_paths.cpp")),
    ("template_tags", include_str!("unit_symbols/template_tags.cpp")),
    ("type_layouts", include_str!("unit_symbols/type_layouts.cpp")),
    ("type_modes", include_str!("unit_symbols/type_modes.cpp")),
    ("value_tags", include_str!("unit_symbols/value_tags.cpp")),
    // Each has one attribute that marks the types of the whole unit, or a lambda.
    (
        "calling_convention",
        "typedef void (__attribute__((sysv_abi)) *PF)(int);
template <class T> void t(T) {}
void use() { t((PF)0); }
// left _Z1tIPU8sysv_abiFviEEvT_
",
    ),
    (
        "nothrow_declaration",
        "__attribute__((nothrow)) void f(int) {}
template <class T> void t(T) {}
void use() { t(f); }
// left _Z1tIPFviEEvT_
",
    ),
    (
        "nothrow_type",
        "typedef void F(int*) __attribute__((nothrow));
void f(F*) {}
// left _Z1fPFvPiE
",
    ),
    (
        "attributed_parameter",
        "typedef void (*PF)(int* p __attribute__((noescape)));
void f(PF) {}
// left _Z1fPFvPiE
",
    ),
    (
        "attributed_type",
        "#if defined(__GNUC__) && !defined(__clang__)
#define _Nonnull
#endif
void f(int* _Nonnull) {}
// left _Z1fPi
",
    ),
    (
        "attributed_lambda",
        "template <class F> int call(F f) { return f(1); }
inline int f() { return call([](int x) __attribute__((annotate(\"a\"))) { return x; }); }
int use() { return f(); }
// left _Z4callIZ1fvEUliE_EiT_
// left _ZZ1fvENKUliE_clEi
",
    ),
];

/// An attribute that kiln does not know and g++ writes into a name refuses
/// the names it may be in: those with a function type, or with any type (a
/// return type is one, though it may not be written).
#[test]
fn an_attribute_only_gnu_knows_refuses_the_names_of_its_types() {
    const SOURCE: &str = "typedef int *Fn(const char *, ...) ATTR;\ntypedef int Ob ATTR;\n\
        void takes(Fn *) {}\nvoid object(Ob *) {}\nvoid plain() {}\n\
        template <class T> int t(T *) { return 1; }\n\
        int use(Fn *f, Ob *o) { return t(f) + t(o); }\n";
    const FUNCTIONS: [&str; 3] = ["_Z5takesPFPiPKczE", "_Z1tIFPiPKczEEiPT_", "_Z3usePFPiPKczES_"];
    const OBJECTS: [&str; 3] = ["_Z6objectPi", "_Z1tIiEiPT_", "_Z5plainv"];
    let (real, _) = compilers();
    for (word, objects) in [
        ("", false),
        ("transaction_safe", false),
        ("__transaction_safe__", false),
        ("transaction_unsafe", false),
        ("no_callee_saved_registers", false),
        ("strub", true),
        ("__strub__", true),
    ] {
        let src = SOURCE.replace("ATTR", &format!("__attribute__(({word}))"));
        let tu = parse(&src, 22);
        for r in real.iter().filter(|r| r.compiler.family == Family::Gnu) {
            let rows = unit_symbols(&tu.ast, r.compiler);
            let names = ok_names(&rows);
            let what = format!("{word:?} for {:?}: {names:?}", r.compiler);
            assert!(FUNCTIONS.iter().all(|&n| names.contains(n) == word.is_empty()), "{what}");
            assert!(OBJECTS.iter().all(|&n| names.contains(n) != objects), "{what}");
            let symbols = nm(r, "attribute_only_gnu_knows", &src);
            assert!(names.is_subset(&symbols), "{what}, of {symbols:?}");
        }
    }
}

/// Every `Ok` name for g++ is a symbol of its object, and every symbol of
/// g++ 13's object of a computed role has its name but for those listed. The
/// later versions make aliases for older manglings, which are not compared.
#[test]
fn every_name_for_gnu_is_a_symbol_of_its_object() {
    let (real, _) = compilers();
    let mut compared = 0usize;
    let mut bad = Vec::new();
    for (name, src) in PROGRAMS {
        let list = |what: &str| -> Vec<&str> {
            src.lines().filter_map(|l| l.strip_prefix("// ")?.strip_prefix(what)).collect()
        };
        let (idle, left) = (listed(&list("idle ")), list("left "));
        let tu = parse(src, 22);
        let every = [13, 14, 16].map(|v| ok_names(&unit_symbols(&tu.ast, Compiler::gnu(v))));
        for n in idle.iter().filter(|&n| !every.iter().any(|names| names.contains(n))) {
            bad.push(format!("{name}: listed as idle, but not named {n}"));
        }
        for r in real.iter().filter(|r| r.compiler.family == Family::Gnu) {
            let rows = unit_symbols(&tu.ast, r.compiler);
            let symbols = nm(r, name, src);
            let names = ok_names(&rows);
            compared += names.intersection(&symbols).count();
            let who = format!("{} {name}", r.command);
            let mut wrong = |what: &str, n: &str| bad.push(format!("{who}: {what} {n}"));
            for n in names.difference(&symbols) {
                if !idle.contains(n) {
                    wrong("no symbol", n);
                }
            }
            for n in derived_names(&rows).intersection(&symbols) {
                wrong("NoSymbol, but a symbol", n);
            }
            if r.compiler.version != 13 {
                continue;
            }
            for n in symbols.difference(&names).filter(|n| in_scope(n)) {
                if !left.contains(&n.as_str()) {
                    wrong("not named", n);
                }
            }
            for n in left.iter().filter(|&&n| names.contains(n) || !symbols.contains(n)) {
                wrong("listed, but named or no symbol", n);
            }
        }
    }
    eprintln!("unit symbols: {compared} names of the programs compared with g++");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The symbols and comdats of the module kiln makes of `tu`.
fn kiln_symbols(tu: &mut ParsedTu, level: u32) -> BTreeSet<String> {
    let opts = CodegenOptions { clang_compat: level, ..CodegenOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let m = emit(&mut tu.ast, &mut tu.oven, &target, &opts).expect("code generation");
    let mut out: BTreeSet<String> = m.functions().map(|(_, f)| f.name().to_owned()).collect();
    out.extend(m.global_ids().map(|g| m.global(g).name().to_owned()));
    out.extend(m.alias_ids().map(|a| m.alias(a).name().to_owned()));
    // `$name = comdat any`.
    out.extend(m.to_text().lines().filter_map(|l| {
        let (name, _) = l.strip_prefix('$')?.split_once(" = comdat")?;
        Some(name.trim_matches('"').to_owned())
    }));
    out
}

/// The accessor names what code generation names.
#[test]
fn every_name_is_the_one_kiln_emits() {
    let mut bad = Vec::new();
    for level in [19, 22] {
        for case in CASES {
            let mut tu = parse(case.src, level);
            let rows = unit_symbols(&tu.ast, Compiler::clang(level));
            let symbols = kiln_symbols(&mut tu, level);
            let who = format!("kiln at {level}, {}", case.name);
            let must = declared_names(&tu.ast, &rows);
            disagreements(&who, &must, &rows, &symbols, case.idle, case.clang, &mut bad);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A form g++ and clang are known to name apart.
struct Divergence {
    name: &'static str,
    src: &'static str,
    clang: &'static str,
    /// The name each g++ version gives it.
    gnu: &'static [(u32, &'static str)],
}

const DIVERGENCES: &[Divergence] = &[
    Divergence {
        name: "function a closure converts to",
        src: "
inline int f() { int (*p)(int) = [](int x) { return x; }; return p(1); }
int use() { return f(); }
",
        clang: "_ZZ1fvENUliE_8__invokeEi",
        gnu: &[
            (13, "_ZZ1fvENUliE_4_FUNEi"),
            (14, "_ZZ1fvENUliE_4_FUNEi"),
            (16, "_ZZ1fvENUliE_4_FUNEi"),
        ],
    },
    Divergence {
        name: "closure in a constructor",
        src: "
template <class F> struct State { F f; State(F f) : f(f) {} virtual void run() { f(); } };
template <class F> void* start(F f) { return new State<F>(f); }
namespace legacy { struct Pool { Pool(int); void* p; }; Pool::Pool(int) { p = start([] {}); } }
",
        clang: "_ZN5StateIZN6legacy4PoolC1EiE3$_0E3runEv",
        gnu: &[
            (13, "_ZN5StateIZN6legacy4PoolC4EiEUlvE_E3runEv"),
            (14, "_ZN5StateIZN6legacy4PoolC4EiEUlvE_E3runEv"),
            (16, "_ZN5StateIZN6legacy4PoolC4EiEUlvE_E3runEv"),
        ],
    },
    Divergence {
        name: "closure in a function",
        src: "
template <class F> int apply(F f) { return f(1); }
int outer() { return apply([](int z) { return z; }); }
",
        clang: "_Z5applyIZ5outervE3$_0EiT_",
        gnu: &[
            (13, "_Z5applyIZ5outervEUliE_EiT_"),
            (14, "_Z5applyIZ5outervEUliE_EiT_"),
            (16, "_Z5applyIZ5outervEUliE_EiT_"),
        ],
    },
    Divergence {
        name: "class in an expression",
        src: "
namespace n {
template <class T> struct hashable { static constexpr bool value = true; };
template <bool B, class T> struct enable {}; template <class T> struct enable<true, T> { using type = T; };
template <class T> typename enable<hashable<T>::value, int>::type hash(T) { return 1; }
}
int use() { return n::hash(3); }
",
        clang: "_ZN1n4hashIiEENS_6enableIXsr8hashableIT_EE5valueEiE4typeES2_",
        gnu: &[
            (13, "_ZN1n4hashIiEENS_6enableIXsrNS_8hashableIT_EE5valueEiE4typeES3_"),
            (14, "_ZN1n4hashIiEENS_6enableIXsrNS_8hashableIT_EE5valueEiE4typeES3_"),
            (16, "_ZN1n4hashIiEENS_6enableIXsrNS_8hashableIT_EE5valueEiE4typeES3_"),
        ],
    },
    Divergence {
        name: "closure in a default member initializer",
        src: "
namespace legacy { template <class T> struct Opt { int (*call)(const T&) = [](const T& v) { return int(v); }; }; }
int use() { legacy::Opt<bool> o; return o.call(true); }
",
        clang: "_ZNK6legacy3OptIbEUlRKbE_clES3_",
        gnu: &[
            (13, "_ZNK6legacy3OptIbE4callMUlRKbE_clES3_"),
            (14, "_ZNK6legacy3OptIbE4callMUlRKbE_clES3_"),
            (16, "_ZNK6legacy3OptIbE4callMUlRKbE_clES4_"),
        ],
    },
    Divergence {
        name: "constrained template",
        src: "
template <class T> requires (sizeof(T) > 1) int constrained(T) { return 5; }
int use() { return constrained(3); }
",
        clang: "_Z11constrainedIiQgtstT_Li1EEiS0_",
        gnu: &[
            (13, "_Z11constrainedIiEiT_"),
        ],
    },
    Divergence {
        name: "explicit specialization of a static variable template",
        src: "
template <class T> static int v = 1;
template <> int v<char> = 2;
",
        clang: "_ZL1vIcE",
        gnu: &[(13, "_Z1vIcE"), (14, "_Z1vIcE"), (16, "_Z1vIcE")],
    },
    Divergence {
        name: "parameter of a type that depends on another",
        src: "
template <class T, T V> int f() { return V; }
int use() { return f<int, 4>(); }
",
        clang: "_Z1fIiTnT_Li4EEiv",
        gnu: &[(13, "_Z1fIiLi4EEiv"), (14, "_Z1fIiLi4EEiv"), (16, "_Z1fIiLi4EEiv")],
    },
    Divergence {
        name: "empty pack of values",
        src: "
template <int... N> int f() { return 1; }
int use() { return f<>(); }
",
        clang: "_Z1fITpTniJEEiv",
        gnu: &[(13, "_Z1fIJEEiv"), (14, "_Z1fIJEEiv"), (16, "_Z1fIJEEiv")],
    },
    Divergence {
        name: "parameter declared auto",
        src: "
template <auto V> int f() { return V; }
int use() { return f<3>(); }
",
        clang: "_Z1fITnDaLi3EEiv",
        gnu: &[(13, "_Z1fILi3EEiv")],
    },
    Divergence {
        name: "value nullptr",
        src: "
template <decltype(nullptr)> int f() { return 1; }
int use() { return f<nullptr>(); }
",
        clang: "_Z1fILDn0EEiv",
        gnu: &[(13, "_Z1fILDnEEiv"), (14, "_Z1fILDnEEiv"), (16, "_Z1fILDnEEiv")],
    },
    Divergence {
        name: "long double value",
        src: "
template <long double D> int f() { return D > 1; }
int use() { return f<2.0L>(); }
",
        clang: "_Z1fILe40008000000000000000EEiv",
        gnu: &[
            (13, "_Z1fILe00000000000040008000000000000000EEiv"),
            (14, "_Z1fILe00000000000040008000000000000000EEiv"),
        ],
    },
    Divergence {
        name: "address of an element",
        src: "
int arr[3];
template <int* P> int f() { return *P; }
int use() { return f<&arr[1]>(); }
",
        clang: "_Z1fIXadsoiL_Z3arrE4EEEiv",
        gnu: &[
            (13, "_Z1fIXadixL_Z3arrELl1EEEiv"),
            (14, "_Z1fIXadixL_Z3arrELl1EEEiv"),
            (16, "_Z1fIXadixL_Z3arrELl1EEEiv"),
        ],
    },
    Divergence {
        name: "address of an array",
        src: "
int arr[3];
template <int* P> int f() { return *P; }
int use() { return f<arr>(); }
",
        clang: "_Z1fIXadsoiL_Z3arrEEEEiv",
        gnu: &[
            (13, "_Z1fIXadL_Z3arrEEEiv"),
            (14, "_Z1fIXadL_Z3arrEEEiv"),
            (16, "_Z1fIXadL_Z3arrEEEiv"),
        ],
    },
    Divergence {
        name: "abi tag of a function template",
        src: "
template <class T> __attribute__((abi_tag(\"x\"))) T f(T t) { return t; }
int use() { return f(1); }
",
        clang: "_Z1fB1xIiET_S0_",
        gnu: &[(13, "_Z1fIiET_S0_")],
    },
    Divergence {
        name: "abi tag of an internal function's return type",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
static T f(int) { return T(); }
int use() { return f(1).v; }
",
        clang: "_ZL1fB1xi",
        gnu: &[(13, "_ZL1fi"), (14, "_ZL1fi"), (16, "_ZL1fi")],
    },
    Divergence {
        name: "abi tag of a static local",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
inline T f() { static T s; return s; }
int use() { return f().v; }
",
        clang: "_ZZ1fB1xvE1sB1x",
        gnu: &[(13, "_ZZ1fB1xvE1s"), (14, "_ZZ1fB1xvE1s"), (16, "_ZZ1fB1xvE1s")],
    },
    Divergence {
        name: "abi tag of a static local and a parameter",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
inline int f(T*) { static T s; return s.v; }
int use() { return f(nullptr); }
",
        clang: "_ZZ1fP1TB1xE1s",
        gnu: &[(13, "_ZZ1fP1TB1xE1sB1x"), (14, "_ZZ1fP1TB1xE1sB1x"), (16, "_ZZ1fP1TB1xE1sB1x")],
    },
    Divergence {
        name: "abi tag of a static local, function not inline",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
int f() { static T s; return s.v; }
",
        clang: "_ZZ1fvE1sB1x",
        gnu: &[(13, "_ZZ1fvE1s"), (14, "_ZZ1fvE1s"), (16, "_ZZ1fvE1s")],
    },
    Divergence {
        name: "abi tag of a local class's member, function not inline",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
int f() { struct L { T g() { return T(); } }; return L().g().v; }
",
        clang: "_ZZ1fvEN1L1gB1xEv",
        gnu: &[(13, "_ZZ1fvEN1L1gEv"), (14, "_ZZ1fvEN1L1gEv"), (16, "_ZZ1fvEN1L1gEv")],
    },
    Divergence {
        name: "enable_if attribute",
        src: "
__attribute__((enable_if(true, \"\"))) inline int f(int n) { return n; }
int use() { return f(1); }
",
        clang: "_Z1fUa9enable_ifILb1EEi",
        gnu: &[(13, "_Z1fi"), (14, "_Z1fi"), (16, "_Z1fi")],
    },
    Divergence {
        name: "abi tag of a deduced return type",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
template <class P> auto f(P) { return T(); }
int use() { return f(1).v; }
",
        clang: "_Z1fB1xIiEDaT_",
        gnu: &[(13, "_Z1fIiEDaT_"), (14, "_Z1fIiEDaT_"), (16, "_Z1fIiEDaT_")],
    },
    Divergence {
        name: "abi tag of the function of a local type",
        src: "
struct __attribute__((abi_tag(\"x\"))) T { int v; };
template <class U> int take(U) { return 1; }
inline T f() { struct L {}; take(L()); return T(); }
int use() { return f().v; }
",
        clang: "_Z4takeIZ1fB1xvE1LEiT_",
        gnu: &[
            (13, "_Z4takeIZ1fvE1LEiT_"),
            (14, "_Z4takeIZ1fvE1LEiT_"),
            (16, "_Z4takeIZ1fvE1LEiT_"),
        ],
    },
    Divergence {
        name: "closure in a variable template",
        src: "
template <class F> int call(F f) { return f(1); }
template <class T> int v = call([](T) { return 1; });
int use() { return v<int>; }
",
        clang: "_Z4callIN1vIiEMUliE_EEiT_",
        gnu: &[
            (13, "_Z4callIN1vIiEUliE_EEiT_"),
            (14, "_Z4callIN1vIiEUliE_EEiT_"),
            (16, "_Z4callIN1vIiEUliE_EEiT_"),
        ],
    },
    Divergence {
        name: "closure in a member's initializer in the class",
        src: "
struct C { static inline auto s = [](int) { return 9; }; };
int use() { return C::s(1); }
",
        clang: "_ZNK1C1sMUliE_clEi",
        gnu: &[(13, "_ZNK1CUliE_clEi"), (14, "_ZNK1CUliE_clEi")],
    },
    Divergence {
        name: "closure in an inline member's initializer outside the class",
        src: "
int f(int);
struct C { static int s; };
inline int C::s = [](int i) { return f(i); }(1);
int use() { return C::s; }
",
        clang: "_ZNK1C1sMUliE_clEi",
        gnu: &[(13, "_ZNK1CUliE_clEi"), (14, "_ZNK1CUliE_clEi"), (16, "_ZNK1CUliE_clEi")],
    },
    Divergence {
        name: "closure in a member's initializer",
        src: "
template <class F> int call(F f) { return f(1); }
struct C { static int s; };
int C::s = call([](int) { return 9; });
",
        clang: "_Z4callIN1C3$_0EEiT_",
        gnu: &[
            (13, "_Z4callIN1CUliE_EEiT_"),
            (14, "_Z4callIN1CUliE_EEiT_"),
            (16, "_Z4callIN1CUliE_EEiT_"),
        ],
    },
    Divergence {
        name: "unnamed class an alias names",
        src: "
using U = struct { int q; };
int f(U) { return 1; }
",
        clang: "_Z1f1U",
        gnu: &[(13, "_Z1f8._anon_0"), (14, "_Z1f8._anon_0"), (16, "_Z1f8._anon_0")],
    },
    Divergence {
        name: "unnamed class of a variable",
        src: "
template <class T> int take(T) { return 1; }
struct { int q; } g;
int use() { return take(g); }
",
        clang: "_Z4takeI3$_0EiT_",
        gnu: &[
            (13, "_Z4takeI8._anon_0EiT_"),
            (14, "_Z4takeI8._anon_0EiT_"),
            (16, "_Z4takeI8._anon_0EiT_"),
        ],
    },
    Divergence {
        name: "unnamed class of a function",
        src: "
template <class T> int take(T) { return 1; }
int f() { struct { int q; } g; return take(g); }
",
        clang: "_Z4takeIZ1fvE3$_0EiT_",
        gnu: &[
            (13, "_Z4takeIZ1fvEUt_EiT_"),
            (14, "_Z4takeIZ1fvEUt_EiT_"),
            (16, "_Z4takeIZ1fvEUt_EiT_"),
        ],
    },
    Divergence {
        name: "local class of a constructor",
        src: "
template <class T> int take(T) { return 1; }
struct C { C() { struct L {}; take(L()); } };
void use() { C c; }
",
        clang: "_Z4takeIZN1CC1EvE1LEiT_",
        gnu: &[
            (13, "_Z4takeIZN1CC4EvE1LEiT_"),
            (14, "_Z4takeIZN1CC4EvE1LEiT_"),
            (16, "_Z4takeIZN1CC4EvE1LEiT_"),
        ],
    },
    Divergence {
        name: "member of an alias template specialization",
        src: "
template <class T> struct A { using type = T; };
template <class T> using B = A<T>;
template <class T> typename B<T>::type f(T t) { return t; }
int use() { return f(1); }
",
        clang: "_Z1fIiEN1AIT_E4typeES1_",
        gnu: &[(13, "_Z1fIiEN1BIT_E4typeES1_"), (14, "_Z1fIiEN1BIT_E4typeES1_")],
    },
    Divergence {
        name: "inherited constructor that repeats a component",
        src: "
struct B { B(const char*, const char*) {} };
struct D : B { using B::B; int d = 1; };
int use() { D d(\"a\", \"b\"); return d.d; }
",
        clang: "_ZN1DCI21BEPKcS1_",
        gnu: &[(13, "_ZN1DCI21BEPKcS2_"), (14, "_ZN1DCI21BEPKcS2_"), (16, "_ZN1DCI21BEPKcS2_")],
    },
    Divergence {
        name: "constant of an unnamed namespace",
        src: "
int sink(int);
namespace { const int c = sink(1); int v = sink(2); int f() { return 1; } }
int use() { return c + v + f(); }
",
        clang: "_ZN12_GLOBAL__N_11cE",
        gnu: &[
            (13, "_ZN12_GLOBAL__N_1L1cE"),
            (14, "_ZN12_GLOBAL__N_1L1cE"),
            (16, "_ZN12_GLOBAL__N_1L1cE"),
        ],
    },
    Divergence {
        name: "function of an unnamed namespace",
        src: "
int sink(int);
namespace { const int c = sink(1); int v = sink(2); int f() { return 1; } }
int use() { return c + v + f(); }
",
        clang: "_ZN12_GLOBAL__N_11fEv",
        gnu: &[(16, "_ZN12_GLOBAL__N_1L1fEv")],
    },
];

/// The reason for `subject` in `role`.
fn answer<'r>(rows: &'r [UnitSymbol], s: Subject, role: &Role) -> &'r Result<SymbolName, Reason> {
    let row = rows.iter().find(|(x, r, _)| *x == s && r == role);
    &row.expect("the subject is listed for g++ too").2
}

/// Clang's name of each divergent form is given for clang; for g++ the same
/// entity answers `KnownDivergence`. That the compilers do name it so is
/// asked of those installed.
#[test]
fn known_divergences_are_reasons() {
    let (real, _) = compilers();
    for d in DIVERGENCES {
        for level in [19, 22] {
            let tu = parse(d.src, level);
            let clang = unit_symbols(&tu.ast, Compiler::clang(level));
            let (subject, role, _) = clang
                .iter()
                .find(|(_, _, n)| n.as_ref().is_ok_and(|n| n.as_bytes() == d.clang.as_bytes()))
                .unwrap_or_else(|| panic!("{} at {level}: {clang:#?}", d.name));
            for &(v, _) in d.gnu {
                let gnu = unit_symbols(&tu.ast, Compiler::gnu(v));
                let got = answer(&gnu, *subject, role);
                assert_eq!(*got, Err(Reason::KnownDivergence), "{} for g++ {v}", d.name);
            }
        }
        for r in &real {
            let gnu = d.gnu.iter().find(|(v, _)| *v == r.compiler.version);
            let (has, lacks) = match (r.compiler.family, gnu) {
                (Family::Clang, _) => (d.clang, d.gnu[0].1),
                (Family::Gnu, Some((_, name))) => (*name, d.clang),
                (Family::Gnu, None) => continue,
            };
            let symbols = nm(r, d.name, d.src);
            assert!(symbols.contains(has), "{} {}: {has} not in {symbols:?}", r.command, d.name);
            assert!(!symbols.contains(lacks), "{} {}: {lacks}", r.command, d.name);
        }
    }
}

/// The answers for the declarations of `src` whose name is `name`.
fn answers(ast: &Ast, compiler: Compiler, name: &str) -> Vec<(Role, Result<String, Reason>)> {
    unit_symbols(ast, compiler)
        .into_iter()
        .filter(|(s, _, _)| {
            matches!(s, Subject::Decl(d) if kiln_abi::mangle::decl_name(ast, *d) == name)
        })
        .map(|(_, r, n)| (r, n.map(|n| text(&n))))
        .collect()
}

fn answers_in(src: &str, compiler: Compiler, name: &str) -> Vec<(Role, Result<String, Reason>)> {
    answers(&parse(src, level_of(compiler)).ast, compiler, name)
}

#[test]
fn a_compiler_that_is_not_modelled_answers_not_modelled() {
    let src = "int f() { return 1; } template <class T> void t(T) {}";
    let tu = parse(src, 22);
    let flags = |fabi_version, clang_abi_compat| AbiFlags { fabi_version, clang_abi_compat };
    let with = |c: Compiler, abi| Compiler { abi, ..c };
    let refused = [
        Compiler::clang(20),
        Compiler::gnu(12),
        Compiler::gnu(15),
        with(Compiler::clang(22), flags(None, Some(17))),
        with(Compiler::clang(22), flags(Some(11), None)),
        with(Compiler::gnu(14), flags(Some(11), None)),
        with(Compiler::gnu(14), flags(None, Some(22))),
    ];
    for c in refused {
        let got = answers(&tu.ast, c, "f");
        assert_eq!(got, [(Role::Declaration, Err(Reason::NotModelled))], "{c:?}");
        // A template has no symbol whatever the compiler is.
        let got = answers(&tu.ast, c, "t");
        assert_eq!(got, [(Role::Declaration, Err(Reason::Dependent))], "{c:?}");
    }
    let accepted = [
        with(Compiler::clang(22), flags(None, Some(22))),
        with(Compiler::gnu(14), flags(Some(0), None)),
    ];
    for c in accepted {
        assert_eq!(
            answers(&tu.ast, c, "f"),
            [(Role::Declaration, Ok("_Z1fv".to_owned()))],
            "{c:?}"
        );
    }
    // A form g++ is not known to name as clang does.
    let src = "
template <class T> auto g(T t) -> decltype(t + 1) { return t; }
int use() { return g(1); }
";
    let row = |n| (Role::Declaration, n);
    let got = answers_in(src, Compiler::gnu(14), "g");
    assert!(got.contains(&row(Err(Reason::NotModelled))), "{got:?}");
    let got = answers_in(src, Compiler::clang(22), "g");
    assert!(got.contains(&row(Ok("_Z1gIiEDTplfp_Li1EET_".to_owned()))), "{got:?}");
}

#[test]
fn an_expression_without_encoding_is_unmangleable() {
    let src = "
struct T0 { int a; };
template <class T> auto f(T t) -> decltype(t + __builtin_offsetof(T0, a)) { throw 0; }
void use() { f(1); }
";
    for c in [Compiler::clang(19), Compiler::clang(22)] {
        let got = answers_in(src, c, "f");
        assert!(got.contains(&(Role::Declaration, Err(Reason::Unmangleable))), "{got:?}");
    }
}

#[test]
fn an_entity_that_is_never_emitted_has_no_symbol() {
    let src = "
struct D { D(); ~D(); };
consteval int imm() { return 1; }
void gone() = delete;
inline int fixed() { static int s = 3; return ++s; }
struct Abs { Abs(); virtual void p() = 0; };
struct Virt : virtual D { Virt(); };
inline int plain = 3;
static thread_local int own = 4;
int use() { return fixed() + plain + own; }
";
    for c in [Compiler::clang(19), Compiler::clang(22)] {
        let tu = parse(src, c.version);
        let none = Err(Reason::NoSymbol);
        let got = |name| answers(&tu.ast, c, name);
        assert_eq!(got("imm"), [(Role::Declaration, none.clone())]);
        assert_eq!(got("gone"), [(Role::Declaration, none.clone())]);
        let statics =
            [(Role::StaticLocal, Ok("_ZZ5fixedvE1s".to_owned())), (Role::Guard, none.clone())];
        assert_eq!(got("s"), statics);
        assert_eq!(
            got("plain"),
            [(Role::Declaration, Ok("plain".to_owned())), (Role::Guard, none.clone())]
        );
        let own = [
            (Role::Declaration, Ok("_ZL3own".to_owned())),
            (Role::TlsWrapper, none.clone()),
            (Role::TlsInit, none.clone()),
        ];
        assert_eq!(got("own"), own);
        let rows = unit_symbols(&tu.ast, c);
        let ctor = |class: &str, role: &Role| {
            rows.iter()
                .find(|(s, r, _)| {
                    let Subject::Decl(d) = *s else { return false };
                    r == role
                        && !tu.ast.decls.get(d).has(DeclFlags::IMPLICIT)
                        && tu
                            .ast
                            .decls
                            .get(d)
                            .ctx()
                            .is_some_and(|x| kiln_abi::mangle::decl_name(&tu.ast, x) == class)
                })
                .map(|(_, _, n)| n.as_ref().map(text).map_err(|&r| r))
        };
        let (complete, base) =
            (Role::StructorVariant(Structor::Complete), Role::StructorVariant(Structor::Base));
        assert_eq!(ctor("Abs", &complete), Some(none.clone()));
        assert_eq!(ctor("Abs", &base), Some(Ok("_ZN3AbsC2Ev".to_owned())));
        assert_eq!(ctor("Virt", &complete), Some(Ok("_ZN4VirtC1Ev".to_owned())));
        assert_eq!(ctor("Virt", &Role::StructorComdat), Some(none));
    }
}

#[test]
fn a_templated_entity_is_dependent() {
    let src = "
template <class T> struct B { T f(T a) { static T s = a; return s; } virtual ~B(); };
template <class T> T v = T(1);
";
    let tu = parse(src, 22);
    for c in [Compiler::clang(22), Compiler::gnu(14)] {
        for name in ["f", "s", "v"] {
            let got = answers(&tu.ast, c, name);
            assert!(!got.is_empty(), "{name}");
            assert!(got.iter().all(|(_, n)| *n == Err(Reason::Dependent)), "{name}: {got:?}");
        }
    }
}

/// The roles this accessor lists without a name.
#[test]
fn a_role_that_is_not_computed_says_so() {
    let src = "
struct V { int q; };
struct S : virtual V { virtual int m(); };
struct P { int x; };
template <P p> int param() { return p.x; }
const V& ref = V{1};
int use() { return param<P{2}>() + ref.q; }
";
    let tu = parse(src, 22);
    let rows = unit_symbols(&tu.ast, Compiler::clang(22));
    let roles = [
        Role::Vtable,
        Role::Vtt,
        Role::ConstructionVtable { base_path: None },
        Role::Typeinfo,
        Role::TypeinfoName,
        Role::Thunk { slot: None },
        Role::ReferenceTemporary { index: 0 },
        Role::TemplateParameterObject,
    ];
    for role in roles {
        let of_role: Vec<_> = rows.iter().filter(|(_, r, _)| *r == role).collect();
        assert!(!of_role.is_empty(), "{role:?}");
        for (s, _, n) in of_role {
            assert_eq!(*n, Err(Reason::NotComputed), "{role:?} of {s:?}");
        }
    }
}

/// Names the unit does not settle: what clang generates first decides.
#[test]
fn a_name_that_depends_on_generation_order_is_not_computed() {
    let src = "
int sink(int);
int late(int y) { auto a = [y](int x) { return sink(x + y); }; auto b = [y](int x) { return sink(x * y); }; return b(1) + a(2); }
template <class F> auto deduced(F f) { return f(2); }
int eager() { auto a = [](int x) { return sink(x); }; int r = a(1); return r + deduced([](int x) { return sink(-x); }); }
inline int skips(int n) { if (false) { static int x = sink(1); } { static int x = sink(2); n += x; } return n; }
template <class T> int drops(T n) { if constexpr (sizeof(T) > 100) { static int x = sink(1); } { static int x = sink(2); n += x; } return n; }
int use() { return late(1) + eager() + skips(2) + drops(3); }
";
    for c in [Compiler::clang(19), Compiler::clang(22)] {
        let tu = parse(src, c.version);
        let calls = answers(&tu.ast, c, "operator()");
        assert_eq!(calls, vec![(Role::Declaration, Err(Reason::NotComputed)); 4]);
        let deduced = answers(&tu.ast, c, "deduced");
        assert!(deduced.contains(&(Role::Declaration, Err(Reason::NotComputed))), "{deduced:?}");
        let x = answers(&tu.ast, c, "x");
        assert!(
            !x.is_empty()
                && x.iter()
                    .all(|(_, n)| { matches!(n, Err(Reason::NotComputed | Reason::Dependent)) }),
            "{x:?}"
        );
    }
    // Without the static-initialization facts no guard is known.
    let tu = parse_with(
        "int sink(int); inline int f() { static int s = sink(1); return s; }",
        22,
        false,
    );
    let got = answers(&tu.ast, Compiler::clang(22), "s");
    let want =
        [(Role::StaticLocal, Ok("_ZZ1fvE1s".to_owned())), (Role::Guard, Err(Reason::NotComputed))];
    assert_eq!(got, want);
}

/// A form kiln names otherwise than clang does.
struct Apart {
    levels: &'static [u32],
    src: &'static str,
    /// The declaration the symbol is of; empty for a constructor and for a
    /// structured binding.
    of: &'static str,
    clang: &'static str,
    kiln: &'static str,
    reason: Reason,
}

const APART: &[Apart] = &[
    // An overloaded member of the implicit object, in a signature.
    Apart {
        levels: &[19, 22],
        src: "
struct S { long o(int); char o(double); template <class U> auto e(U x) -> decltype(o(x)) { return 1; } };
int use() { S s; return s.e(1); }
",
        of: "e",
        clang: "_ZN1S1eIiEEDTcl1ofp_EET_",
        kiln: "_ZN1S1eIiEEDTcldtdefpT1ofp_EET_",
        reason: Reason::KnownDivergence,
    },
    // The same where the member is looked up again in each instantiation.
    Apart {
        levels: &[19, 22],
        src: "
struct B { long o(int); char o(double); };
template <class T> struct S : B { int g() { return [this](auto x) requires requires { o(x); } { return 1; }(1); } };
int use() { S<int> s; return s.g(); }
",
        of: "operator()",
        clang: "_ZZN1SIiE1gEvENKUlT_E_clIiEEDaS1_QrqXcl1ofp_EE",
        kiln: "_ZZN1SIiE1gEvENKUlT_E_clIiEEDaS1_QrqXcldtdefpT1ofp_EE",
        reason: Reason::KnownDivergence,
    },
    // Closure types of two blocks of a namespace.
    Apart {
        levels: &[19, 22],
        src: "
namespace N { template <class T = decltype([] { return 1; })> struct A { int f() { return T{}(); } }; }
namespace N { template <class T = decltype([] { return 2; })> struct C { int f() { return T{}(); } }; }
int use() { return N::A<>{}.f() + N::C<>{}.f(); }
",
        of: "operator()",
        clang: "_ZNK1NUlvE_clEv",
        kiln: "_ZNK1NUlvE0_clEv",
        reason: Reason::KnownDivergence,
    },
    // A tag used before its definition outside the inline namespace.
    Apart {
        levels: &[19, 22],
        src: "
namespace L { inline namespace v { struct C; } }
int before(L::C*) { return 1; }
struct L::C { int i; };
",
        of: "before",
        clang: "_Z6beforePN1L1v1CE",
        kiln: "_Z6beforePN1L1CE",
        reason: Reason::NotComputed,
    },
    // A local class and a static local of one name.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int);
template <class T> int take(T) { return 1; }
static int f(int k) { { struct x { int q; }; k += take(x{}); } static int x = sink(k); return x; }
int use() { return f(1); }
",
        of: "x",
        clang: "_ZZL1fiE1x_0",
        kiln: "_ZZL1fiE1x",
        reason: Reason::NotComputed,
    },
    // Local classes of one name, the second of which is named first.
    Apart {
        levels: &[19, 22],
        src: "
template <class T> int take(T) { return 1; }
static int f(int k) { { struct A {}; A a; (void)a; } { struct A { int i; }; k += take(A{}); } return k; }
int use() { return f(1); }
",
        of: "take",
        clang: "_Z4takeIZL1fiE1AEiT_",
        kiln: "_Z4takeIZL1fiE1A_0EiT_",
        reason: Reason::NotComputed,
    },
    // A template instantiated in an `extern "C"` block, and its static.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int);
template <class T> int fn(T) { static int s = sink(1); return s; }
extern \"C\" { template int fn<int>(int); }
",
        of: "fn",
        clang: "_Z2fnIiEiT_",
        kiln: "fn",
        reason: Reason::KnownDivergence,
    },
    Apart {
        levels: &[19, 22],
        src: "
int sink(int);
template <class T> int fn(T) { static int s = sink(1); return s; }
extern \"C\" { template int fn<int>(int); }
",
        of: "s",
        clang: "_ZZ2fnIiEiT_E1s",
        kiln: "_ZZ2fnE1s",
        reason: Reason::KnownDivergence,
    },
    // `C{I}` in a member template of a specialization.
    Apart {
        levels: &[19],
        src: "
struct C { constexpr C(int) {} };
constexpr int c(C) { return 0; }
template <int> struct N { typedef int type; };
template <class T> struct E { template <int I> typename N<c(C{I})>::type m() { return 1; } };
int use() { return E<int>().m<0>(); }
",
        of: "m",
        clang: "_ZN1EIiE1mILi0EEEN1NIXclL_Z1c1CEcvS3_T_EEE4typeEv",
        kiln: "_ZN1EIiE1mILi0EEEN1NIXclL_Z1c1CEtlS3_T_EEEE4typeEv",
        reason: Reason::KnownDivergence,
    },
    // The typedef's name of a local class, while the class is completed.
    Apart {
        levels: &[19, 22],
        src: "
template <class T> int take(T);
template <class T> auto rec() { typedef struct { int g() { return take(*this); } } L; return L{}.g(); }
int use() { return rec<int>(); }
template <class T> int take(T) { return 1; }
",
        of: "take",
        clang: "_Z4takeIZ3recIiEDavE1LEiT_",
        kiln: "_Z4takeIZ3recIiEDavEUt_EiT_",
        reason: Reason::NotComputed,
    },
    // An object of another type than the parameter refers to, as the argument
    // of a class template.
    Apart {
        levels: &[19, 22],
        src: "
int gi;
template <const int& R> struct H { int get() { return R; } };
int use() { return H<gi>().get(); }
",
        of: "get",
        clang: "_ZN1HIL_Z2giEE3getEv",
        kiln: "_ZN1HIXcvRKiL_Z2giEEE3getEv",
        reason: Reason::KnownDivergence,
    },
    // An internal operator function: clang marks identifiers only.
    Apart {
        levels: &[19, 22],
        src: "
struct A { int v; };
static bool operator==(const A& a, const A& b) { return a.v == b.v; }
bool use(A a) { return a == a; }
",
        of: "operator==",
        clang: "_ZeqRK1AS1_",
        kiln: "_ZLeqRK1AS1_",
        reason: Reason::KnownDivergence,
    },
    // A template-id that names a function, beside a dependent operand.
    Apart {
        levels: &[19, 22],
        src: "
template <int I> int fn(int) { return 1; }
template <class U> auto a(U u) -> decltype(&fn<8>, U(u)) { return u; }
int use() { return a(1); }
",
        of: "a",
        clang: "_Z1aIiEDTcmad2fnILi8EEcvT_fp_ES0_",
        kiln: "_Z1aIiEDTcmadL_Z2fnILi8EEiiEcvT_fp_ES1_",
        reason: Reason::NotComputed,
    },
    // A constructor inherited from a constrained template.
    Apart {
        levels: &[19, 22],
        src: "
struct B { template <class T> requires (sizeof(T) > 1) B(T) {} };
struct D : B { using B::B; };
void use() { D d(1); }
",
        of: "",
        clang: "_ZN1DCI21BIiQgtstT_Li1EEES0_",
        kiln: "_ZN1DCI21BIiEET_",
        reason: Reason::KnownDivergence,
    },
    // An explicit specialization of a constrained member function.
    Apart {
        levels: &[19, 22],
        src: "
template <class T> struct S { void f() requires (sizeof(T) > 1); };
template <> void S<int>::f() {}
",
        of: "f",
        clang: "_ZN1SIiE1fEv",
        kiln: "_ZN1SIiE1fEvQgtstT_Li1E",
        reason: Reason::KnownDivergence,
    },
    // An explicit specialization written around the inline namespace.
    Apart {
        levels: &[19, 22],
        src: "
inline namespace I { template <class T> int pf(T) { return 1; } }
template <> int pf(int) { return 7; }
",
        of: "pf",
        clang: "_Z2pfIiEiT_",
        kiln: "_ZN1I2pfIiEEiT_",
        reason: Reason::KnownDivergence,
    },
    // A local class declared twice.
    Apart {
        levels: &[19, 22],
        src: "
inline int f() { struct L; struct L { int g() { return 1; } }; return L().g(); }
int use() { return f(); }
",
        of: "g",
        clang: "_ZZ1fvEN1L1gE_0v",
        kiln: "_ZZ1fvEN1L1gEv",
        reason: Reason::KnownDivergence,
    },
    // Local classes of one name in a function that is not inline.
    Apart {
        levels: &[19, 22],
        src: "
void f() { { struct A { int g() { return 1; } }; } { struct A { int g() { return 1; } }; A().g(); } }
",
        of: "g",
        clang: "_ZZ1fvEN1A1gEv",
        kiln: "_ZZ1fvEN1A1gE_0v",
        reason: Reason::NotComputed,
    },
    // Two static structured bindings.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int); struct S { int x, y; S(int); };
inline int f() { static auto [a, b] = S(1); static auto [c, d] = S(2); return a + d; }
int use() { return f(); }
",
        of: "",
        clang: "_ZZ1fvEDC1c1dE",
        kiln: "_ZZ1fvEDC1c1dE_0",
        reason: Reason::NotComputed,
    },
    // A closure type in the trailing return type of another.
    Apart {
        levels: &[19, 22],
        src: "
template <class F> int tk(F) { return 1; }
inline int s() { auto a = []() -> decltype([] { return 4; }()) { return 4; }; auto w = [] { return 9; }; return tk(a) + tk(w); }
int use() { return s(); }
",
        of: "tk",
        clang: "_Z2tkIZ1svEUlvE_EiT_",
        kiln: "_Z2tkIZ1svEUlvE1_EiT_",
        reason: Reason::KnownDivergence,
    },
    // The same in a trailing requires-clause.
    Apart {
        levels: &[19, 22],
        src: "
template <class F> int tk(F) { return 1; }
inline int s() { auto a = []<class T>(T) requires (sizeof([] { return 4; }) > 0) { return 4; }; auto w = [] { return 9; }; return tk(a) + tk(w); }
int use() { return s(); }
",
        of: "tk",
        clang: "_Z2tkIZ1svEUlvE_EiT_",
        kiln: "_Z2tkIZ1svEUlvE0_EiT_",
        reason: Reason::KnownDivergence,
    },
    // A static anonymous union and a static structured binding: clang does
    // not number the binding of an inline function, and numbers the two
    // together elsewhere.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int); struct S { int x, y; S(int); };
inline int f() { static union { int a; float b; }; a++; static auto [x, y] = S(1); return a + x; }
int use() { return f(); }
",
        of: "",
        clang: "_ZZ1fvEDC1x1yE",
        kiln: "_ZZ1fvEDC1x1yE_0",
        reason: Reason::NotComputed,
    },
    // A static local after one of a discarded statement, in a lambda of an
    // instantiated function.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int);
template <class T> int g(T) { return [] { if constexpr (sizeof(T) > 100) { static int s = sink(1); } { static int s = sink(2); s++; } return 1; }(); }
int use() { return g(1); }
",
        of: "s",
        clang: "_ZZZ1gIiEiT_ENKUlvE_clEvE1s_0",
        kiln: "_ZZZ1gIiEiT_ENKUlvE_clEvE1s",
        reason: Reason::NotComputed,
    },
    // The address of a member of an anonymous union.
    Apart {
        levels: &[19, 22],
        src: "
struct D { union { int m; float f; }; };
template <int D::*P> int f() { return 1; }
int use() { return f<&D::m>(); }
",
        of: "f",
        clang: "_Z1fIXadL_ZN1DUt_1mEEEEiv",
        kiln: "_Z1fIXadL_ZN1D1mEEEEiv",
        reason: Reason::KnownDivergence,
    },
    // The guard of a variable with C language linkage and an abi tag.
    Apart {
        levels: &[19, 22],
        src: "
int sink(int);
struct __attribute__((abi_tag(\"x\"))) T { T(int); ~T(); int v; };
extern \"C\" inline T tv = T(sink(1));
int use() { return tv.v; }
",
        of: "tv",
        clang: "_ZGV2tvB1x",
        kiln: "_ZGV2tv",
        reason: Reason::KnownDivergence,
    },
];

/// Where kiln's name is not clang's, or is so by the order of the unit
/// only, neither is given.
#[test]
fn a_name_kiln_gives_apart_from_clang_is_a_reason() {
    let (real, _) = compilers();
    for a in APART {
        for &level in a.levels {
            let mut tu = parse(a.src, level);
            let rows = unit_symbols(&tu.ast, Compiler::clang(level));
            let names = ok_names(&rows);
            assert!(!names.contains(a.kiln), "{names:?}");
            let got = answers(&tu.ast, Compiler::clang(level), a.of);
            assert!(got.iter().any(|(_, n)| *n == Err(a.reason)), "{} at {level}: {got:?}", a.kiln);
            let symbols = kiln_symbols(&mut tu, level);
            assert!(symbols.contains(a.kiln), "{} not in {symbols:?}", a.kiln);
        }
        let asked = |c: Compiler| c.family == Family::Clang && a.levels.contains(&c.version);
        for r in real.iter().filter(|r| asked(r.compiler)) {
            let symbols = nm(r, "apart", a.src);
            assert!(symbols.contains(a.clang), "{}: {} not in {symbols:?}", r.command, a.clang);
            assert!(!symbols.contains(a.kiln), "{}: {}", r.command, a.kiln);
        }
    }
}

/// A program whose static locals, or whose closure types and what is in
/// them, a family counts otherwise than kiln does.
struct Counted {
    src: &'static str,
    /// What is refused: a declaration's name, in these roles.
    refused: &'static [(&'static str, &'static [Role])],
    /// The names given all the same.
    kept: &'static [&'static str],
    /// A symbol each of these versions makes.
    real: &'static [(&'static [u32], &'static str)],
    /// Names kiln emits for what is refused.
    kiln: &'static [&'static str],
}

const LOCAL: &[Role] = &[Role::StaticLocal, Role::Guard];
const CLANG: &[u32] = &[19, 22];
const EVERY: &[u32] = &[13, 14, 16, 19, 22];

const COUNTED: &[Counted] = &[
    // A static anonymous union, and a static local with its member's name.
    Counted {
        src: "
int sink(int);
inline int f() { { static union { int a; float b; }; a++; } { static int a = sink(1); a++; } static int z = sink(2); return z; }
inline int g() { static int a = sink(1); return a; }
int u() { return f() + g(); }
",
        refused: &[("", LOCAL)],
        kept: &["_ZZ1fvE1z", "_ZGVZ1fvE1z", "_ZZ1gvE1a", "_ZGVZ1gvE1a"],
        real: &[
            (EVERY, "_ZZ1fvE1a"),
            (EVERY, "_ZZ1fvE1a_0"),
            (EVERY, "_ZGVZ1fvE1a_0"),
        ],
        // Kiln has one name for the two variables, an internal error.
        kiln: &[],
    },
    // Two static anonymous unions.
    Counted {
        src: "
inline int f() { { static union { int a; float b; }; a++; } { static union { int q; float r; }; q++; } return 1; }
int u() { return f(); }
",
        refused: &[("", LOCAL)],
        kept: &["_Z1fv"],
        real: &[(EVERY, "_ZZ1fvE1a"), (EVERY, "_ZZ1fvE1q")],
        kiln: &["_ZZ1fvE1q_0"],
    },
    // The union is in a discarded statement, of a lambda's body too: clang
    // counts it.
    Counted {
        src: "
int sink(int);
template <class T> int f(T) { if constexpr (sizeof(T) > 100) { static union { int a; float b; }; a++; } { static int a = sink(1); a++; } return 1; }
template <class T> int g(T) { return [] { if constexpr (sizeof(T) > 100) { static union { int a; float b; }; a++; } { static int a = sink(1); a++; } return 1; }(); }
int u() { return f(1) + g(1); }
",
        refused: &[("a", LOCAL)],
        kept: &["_Z1fIiEiT_"],
        real: &[
            (CLANG, "_ZZ1fIiEiT_E1a_0"),
            (CLANG, "_ZZZ1gIiEiT_ENKUlvE_clEvE1a_0"),
        ],
        kiln: &["_ZZ1fIiEiT_E1a", "_ZZZ1gIiEiT_ENKUlvE_clEvE1a"],
    },
    // The name of a member that is not the union's.
    Counted {
        src: "
int sink(int);
inline int f() { static union { struct { int a; int b; }; float c; }; a++; { static int b = sink(1); a += b; } return 1; }
int u() { return f(); }
",
        refused: &[("", LOCAL), ("b", LOCAL)],
        kept: &["_Z1fv"],
        real: &[(CLANG, "_ZZ1fvE1a"), (CLANG, "_ZZ1fvE1b")],
        kiln: &[],
    },
    // A lambda in a requires-expression, in a variable's initializer.
    Counted {
        src: "
int sink(int);
inline int v = (requires { []{}; }) + []{ return sink(2); }();
inline int w = []{ return sink(3); }();
int use() { return v + w; }
",
        refused: &[],
        kept: &["v", "w"],
        real: &[(CLANG, "_ZNK1vMUlvE_clEv"), (&[16], "_ZNK1vMUlvE0_clEv")],
        kiln: &["_ZNK1vMUlvE0_clEv"],
    },
    // In a function's body.
    Counted {
        src: "
template <class F> int tk(F f) { return f(); }
inline int f() { bool r = requires { []{ return 1; }; }; auto b = []{ static int s = 2; return s; }; return r + tk(b); }
int use() { return f(); }
",
        refused: &[("s", LOCAL), ("operator()", &[Role::Declaration])],
        kept: &["_Z1fv"],
        real: &[
            (&[16, 19], "_ZZ1fvENKUlvE0_clEv"),
            (&[16, 19], "_ZZZ1fvENKUlvE0_clEvE1s"),
            (&[16, 19], "_Z2tkIZ1fvEUlvE0_EiT_"),
            (&[13, 14, 22], "_ZZ1fvENKUlvE_clEv"),
            (&[13, 14, 22], "_ZZZ1fvENKUlvE_clEvE1s"),
            (&[13, 14, 22], "_Z2tkIZ1fvEUlvE_EiT_"),
        ],
        kiln: &[],
    },
    // In a default member initializer; the closure types of a class template
    // are numbered in the class.
    Counted {
        src: "
int sink(int);
struct M { int v = (requires { []{}; }) + []{ return sink(2); }(); int w = []{ return sink(3); }(); };
template <class T> struct C { int m = (requires { []{ return T(1); }; }) + []{ return sink(2); }(); int k = []{ return sink(3); }(); };
int use() { M m; C<int> c; return m.v + m.w + c.m + c.k; }
",
        refused: &[],
        kept: &["_Z3usev"],
        real: &[
            (CLANG, "_ZNK1M1vMUlvE_clEv"),
            (&[22], "_ZNK1CIiEUlvE_clEv"),
            (&[19], "_ZNK1CIiEUlvE1_clEv"),
        ],
        kiln: &["_ZNK1CIiEUlvE1_clEv"],
    },
    // In the body of a generic lambda of a function template.
    Counted {
        src: "
int sink(int);
template <class T> int g(T t) { auto o = [](auto z) { bool r = requires { []{ return 1; }; }; auto b = []{ static int s = sink(2); return s; }; return r + b(); }; return o(t); }
int use() { return g(1); }
",
        refused: &[("s", LOCAL)],
        kept: &["_Z1gIiEiT_"],
        real: &[(&[13, 14, 16], "_ZZZ1gIiEiT_ENKUlS0_E_clIiEEDaS0_ENKUlvE0_clEv")],
        kiln: &[],
    },
];

/// What a family is known to count otherwise than kiln does is a
/// divergence for every family, so that none is given kiln's number.
#[test]
fn what_is_counted_apart_is_a_reason_for_every_family() {
    let modelled = [19, 22].map(Compiler::clang).into_iter();
    for c in modelled.chain([13, 14, 16].map(Compiler::gnu)) {
        for p in COUNTED {
            let tu = parse(p.src, level_of(c));
            let rows = unit_symbols(&tu.ast, c);
            let names = ok_names(&rows);
            for &(of, roles) in p.refused {
                let got: Vec<_> = answers(&tu.ast, c, of)
                    .into_iter()
                    .filter(|(r, n)| roles.contains(r) && *n != Err(Reason::Dependent))
                    .collect();
                assert!(!got.is_empty(), "{of:?} in {}", p.src);
                for (role, n) in got {
                    let who = format!("{c:?}: {role:?} of {of:?} in {}", p.src);
                    assert_eq!(n, Err(Reason::KnownDivergence), "{who}");
                }
            }
            let real = p.real.iter().map(|(_, n)| n);
            for n in real.chain(p.kiln) {
                assert!(!names.contains(*n), "{c:?}: {n} in {}", p.src);
            }
            for n in p.kept {
                assert!(names.contains(*n), "{c:?}: {n} not in {names:?}");
            }
        }
    }
    for level in [19, 22] {
        for p in COUNTED.iter().filter(|p| !p.kiln.is_empty()) {
            let symbols = kiln_symbols(&mut parse(p.src, level), level);
            for n in p.kiln {
                assert!(symbols.contains(*n), "{n} not in {symbols:?}");
            }
        }
    }
    for r in &compilers().0 {
        for p in COUNTED {
            let expected: Vec<_> =
                p.real.iter().filter(|(v, _)| v.contains(&r.compiler.version)).collect();
            if expected.is_empty() {
                continue;
            }
            let symbols = nm(r, "counted", p.src);
            for (_, n) in expected {
                assert!(symbols.contains(*n), "{}: {n} not in {symbols:?}", r.command);
            }
        }
    }
}

/// The rows of the declarations named `of`, for each modelled compiler of
/// `family`.
fn assert_rows(src: &str, of: &str, family: Family, want: &[(Role, Result<&str, Reason>)]) {
    let versions: &[u32] = if family == Family::Clang { &[19, 22] } else { &[13, 14, 16] };
    for &version in versions {
        let c = Compiler { family, version, abi: AbiFlags::default() };
        let want: Vec<_> = want.iter().map(|(r, n)| (r.clone(), n.map(str::to_owned))).collect();
        assert_eq!(answers_in(src, c, of), want, "{of} for {family:?} {version}");
    }
}

/// An alias or a `weakref` is another symbol: clang makes neither the
/// variable's own name nor a TLS wrapper of it.
#[test]
fn an_alias_is_not_computed() {
    let src = "
extern \"C\" { int target = 1; thread_local int ttarget = 2; }
static int wr __attribute__((weakref(\"target\")));
namespace n { extern thread_local int tal __attribute__((alias(\"ttarget\"))); }
int use() { return wr + n::tal; }
";
    let no = Err(Reason::NotComputed);
    assert_rows(src, "wr", Family::Clang, &[(Role::Declaration, no), (Role::Guard, no)]);
    let tls = [(Role::Declaration, no), (Role::TlsWrapper, no), (Role::TlsInit, no)];
    assert_rows(src, "tal", Family::Clang, &tls);
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let symbols = nm(r, "alias", src);
        assert!(symbols.contains("_ZTW7ttarget"), "{}: {symbols:?}", r.command);
        for n in ["_ZL2wr", "_ZTWN1n3talE"] {
            assert!(!symbols.contains(n), "{}: {n} in {symbols:?}", r.command);
        }
    }
}

/// Kiln emits a label that is not UTF-8 with replacement characters.
#[test]
fn a_label_that_is_not_utf8_is_a_divergence() {
    let src = "int x asm(\"\\xff\") = 1;";
    let want = [(Role::Declaration, Err(Reason::KnownDivergence))];
    assert_rows(src, "x", Family::Clang, &want);
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let symbols = nm(r, "label", src);
        assert!(symbols.contains("\\xff"), "{}: {symbols:?}", r.command);
    }
}

/// Another definition may replace a `weak` one, so the unit does not tell
/// whether the variable is initialized by code.
#[test]
fn the_initialization_of_a_weak_thread_local_is_not_computed() {
    let src = "
extern __attribute__((weak)) thread_local int tc = 3;
int use() { return tc; }
";
    let tc: Vec<_> = answers_in(src, Compiler::clang(22), "tc");
    assert!(tc.contains(&(Role::TlsInit, Err(Reason::NotComputed))), "{tc:?}");
    let tc: Vec<_> = answers_in(src, Compiler::clang(19), "tc");
    assert!(tc.contains(&(Role::TlsInit, Err(Reason::NotComputed))), "{tc:?}");
}

/// An inline variable other units cannot name is initialized once anyway.
#[test]
fn an_internal_inline_variable_has_no_guard() {
    let src = "
int sink(int);
namespace { inline int q = sink(1); }
static inline int r = sink(3);
int use() { return q + r; }
";
    let guard = |name| (Role::Guard, name);
    let q = [(Role::Declaration, Ok("_ZN12_GLOBAL__N_11qE")), guard(Err(Reason::NoSymbol))];
    assert_rows(src, "q", Family::Clang, &q);
    let r = [(Role::Declaration, Ok("_ZL1r")), guard(Err(Reason::NoSymbol))];
    assert_rows(src, "r", Family::Clang, &r);
    for r in &compilers().0 {
        let symbols = nm(r, "internal", src);
        let guards: Vec<_> = symbols.iter().filter(|n| n.starts_with("_ZGV")).collect();
        assert!(guards.is_empty(), "{}: {guards:?}", r.command);
    }
}

/// A member pointer converted along a base writes the base's offset, which
/// is not known until the class is laid out.
#[test]
fn a_member_pointer_without_a_layout_is_not_computed() {
    let src = "
struct A { int x; }; struct B { int m; };
template <class T, T P> struct S { int q; };
struct D : A, B { typedef S<int D::*, static_cast<int D::*>(&B::m)> X; };
int only(D::X*) { return 1; }
";
    assert_rows(src, "only", Family::Clang, &[(Role::Declaration, Err(Reason::NotComputed))]);
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let symbols = nm(r, "layout", src);
        let name = "_Z4onlyP1SIM1DiXmcS1_adL_ZN1B1mEE4EEE";
        assert!(symbols.contains(name), "{}: {symbols:?}", r.command);
    }
}

/// g++ guards a `weak` variable that code initializes, and ignores
/// `selectany` for this target: no test compares these forms.
#[test]
fn the_guard_of_a_weak_variable_is_not_modelled_for_gnu() {
    let src = "
int sink(int);
__attribute__((weak)) int w = sink(1);
__attribute__((selectany)) int s = sink(2);
int use() { return w + s; }
";
    let refused = Err(Reason::NotModelled);
    for (of, guard, gnu) in [("w", "_ZGV1w", Ok("w")), ("s", "_ZGV1s", refused)] {
        assert_rows(src, of, Family::Gnu, &[(Role::Declaration, gnu), (Role::Guard, refused)]);
        let clang = [(Role::Declaration, Ok(of)), (Role::Guard, Ok(guard))];
        assert_rows(src, of, Family::Clang, &clang);
    }
}

/// A variable with a constant initializer and no destructor to register has
/// neither a guard nor, for g++, a TLS wrapper. Which other initializers fold
/// is each compiler's own.
#[test]
fn a_variable_no_code_initializes_has_no_guard_for_gnu() {
    let src = "
struct P { int v; constexpr P(int v) : v(v) {} };
inline int f() { static int zero; static P made(3); return ++zero + made.v; }
inline int three = 3;
template <class T> T four = 4;
thread_local int five = 5;
inline long folded = (long)&three;
int use() { return f() + three + four<int> + five + (folded != 0); }
";
    let none = Err(Reason::NoSymbol);
    let local = |n, guard| [(Role::StaticLocal, Ok(n)), (Role::Guard, guard)];
    assert_rows(src, "zero", Family::Gnu, &local("_ZZ1fvE4zero", none));
    // The object of a class with a constructor is not settled.
    assert_rows(src, "made", Family::Gnu, &local("_ZZ1fvE4made", Err(Reason::NotModelled)));
    let inline = [(Role::Declaration, Ok("three")), (Role::Guard, none)];
    assert_rows(src, "three", Family::Gnu, &inline);
    let tls = [(Role::Declaration, Ok("five")), (Role::TlsWrapper, none), (Role::TlsInit, none)];
    assert_rows(src, "five", Family::Gnu, &tls);
    let folded = |n| [(Role::Declaration, Ok("folded")), (Role::Guard, Err(n))];
    assert_rows(src, "folded", Family::Gnu, &folded(Reason::NotModelled));
    assert_rows(src, "folded", Family::Clang, &folded(Reason::NoSymbol));
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Gnu) {
        let symbols = nm(r, "constant", src);
        let derived = |n: &&String| ["_ZGV", "_ZTW", "_ZTH"].iter().any(|p| n.starts_with(p));
        assert_eq!(symbols.iter().find(derived), None, "{}", r.command);
    }
}

/// The forms of initializers g++ runs no code for are a closed list. The
/// program has each of them, and others the compilers fold apart; its object
/// is compared by [`every_name_for_gnu_is_a_symbol_of_its_object`].
#[test]
fn the_static_initializers_of_gnu_are_a_closed_list() {
    let src = include_str!("unit_symbols/initializers.cpp");
    let (listed, others) = src.split_once("// What a compiler folds or not.").unwrap();
    let tu = parse(src, 22);
    for version in [13, 14, 16] {
        let rows = unit_symbols(&tu.ast, Compiler::gnu(version));
        let (mut none, mut unsettled) = (0, 0);
        for (subject, role, answer) in &rows {
            let guards = matches!(role, Role::Guard | Role::TlsInit);
            if !guards || *answer == Err(Reason::Dependent) {
                continue;
            }
            let Subject::Decl(d) = subject else { continue };
            let name = kiln_abi::mangle::decl_name(&tu.ast, *d);
            let defined = |part: &str| {
                part.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == name)
            };
            // The list of the variables, and the one with a call.
            if name == "v" || name == "dynamic" {
                continue;
            }
            if defined(listed) {
                assert_eq!(*answer, Err(Reason::NoSymbol), "{name} for g++ {version}");
                none += 1;
            } else if defined(others) {
                assert_eq!(*answer, Err(Reason::NotModelled), "{name} for g++ {version}");
                unsettled += 1;
            }
        }
        assert!(none > 50 && unsettled > 20, "{none} and {unsettled}");
    }
}

/// g++ runs the constructor of an array's elements that asks whether it is
/// evaluated at compile time, though the initializer is constant.
#[test]
fn the_guard_of_an_array_of_class_objects_is_not_settled_for_gnu() {
    let src = "
constexpr int size(const char *s) {
  if (!__builtin_is_constant_evaluated()) return __builtin_strlen(s);
  int n = 0;
  while (s[n]) ++n;
  return n;
}
struct S { int n; constexpr S(const char *s) : n(size(s)) {} };
int f() { static S one = \"a\"; static S many[] = {\"a\"}; static constexpr S fixed[] = {\"a\"};
          return one.n + many[0].n + fixed[0].n; }
";
    let rows = |n, guard| [(Role::StaticLocal, Ok(n)), (Role::Guard, Err(guard))];
    assert_rows(src, "one", Family::Gnu, &rows("_ZZ1fvE3one", Reason::NotModelled));
    assert_rows(src, "many", Family::Gnu, &rows("_ZZ1fvE4many", Reason::NotModelled));
    assert_rows(src, "fixed", Family::Gnu, &rows("_ZZ1fvE5fixed", Reason::NotModelled));
    assert_rows(src, "many", Family::Clang, &rows("_ZZ1fvE4many", Reason::NoSymbol));
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Gnu) {
        let mut symbols = nm(r, "array_guard", src);
        symbols.retain(|n| n.starts_with("_ZGV"));
        assert_eq!(symbols.into_iter().collect::<Vec<_>>(), ["_ZGVZ1fvE4many"], "{}", r.command);
    }
}

/// LLVM appends the size of the arguments to the name.
#[test]
fn a_decorated_name_is_not_computed() {
    let src = "__attribute__((vectorcall)) double v(double a, double b) { return a + b; }\n";
    for level in [19, 22] {
        let got = answers_in(src, Compiler::clang(level), "v");
        assert_eq!(got, [(Role::Declaration, Err(Reason::NotComputed))]);
    }
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let symbols = nm(r, "decorated", src);
        assert!(symbols.contains("_Z1vdd@@16"), "{}: {symbols:?}", r.command);
    }
}

/// An asm label and the name of an entity with C language linkage are
/// symbols as they are written, for g++ too.
#[test]
fn a_written_name_is_the_symbol_of_gnu() {
    let src = "int lab(int) asm(\"a_label\"); int lab(int) { return 1; } int data asm(\"a_datum\") = 1; extern \"C\" int plain(int) { return 1; } namespace n { extern \"C\" int scoped = 1; }";
    let names = [("lab", "a_label"), ("data", "a_datum"), ("plain", "plain"), ("scoped", "scoped")];
    for version in [13, 14, 16] {
        for (name, symbol) in names {
            let got = answers_in(src, Compiler::gnu(version), name);
            assert!(got.contains(&(Role::Declaration, Ok(symbol.to_owned()))), "{name}: {got:?}");
        }
    }
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Gnu) {
        let symbols = nm(r, "written", src);
        for (_, symbol) in names {
            assert!(symbols.contains(symbol), "{}: {symbol} not in {symbols:?}", r.command);
        }
    }
}

/// The guard of a static local with an asm label: the compilers derive it
/// from the variable's mangled name, kiln from the label.
#[test]
fn a_labelled_static_local_has_no_guard_name() {
    let src = "int sink(int); inline int lab(int n) { static int y asm(\"my_label\") = sink(n); return y; } int use() { return lab(1); }";
    for c in [Compiler::clang(19), Compiler::clang(22)] {
        let want = [
            (Role::StaticLocal, Ok("my_label".to_owned())),
            (Role::Guard, Err(Reason::KnownDivergence)),
        ];
        assert_eq!(answers_in(src, c, "y"), want);
    }
}

/// Identity is the raw bytes: a label's marker is no part of the symbol,
/// and an identifier is its UTF-8.
#[test]
fn a_name_is_the_raw_bytes() {
    let src =
        "int a() asm(\"\\1odd name\"); int a() { return 1; } int \u{e9}t\u{e9}() { return 2; }";
    let tu = parse(src, 22);
    let rows = unit_symbols(&tu.ast, Compiler::clang(22));
    let names: Vec<&[u8]> =
        rows.iter().filter_map(|(_, _, n)| n.as_ref().ok().map(SymbolName::as_bytes)).collect();
    assert!(names.contains(&&b"odd name"[..]), "{names:?}");
    assert!(names.contains(&&b"_Z5\xc3\xa9t\xc3\xa9v"[..]), "{names:?}");
}

/// `KILN_UNIT_SYMBOLS_FILES=<path>[:<path>...]`: prints, for each program
/// and installed compiler that takes it, the names without a symbol and
/// the symbols without a name, with the reasons given. A search tool: what
/// a program does not use is without a symbol too.
#[test]
fn listed_files_report() {
    let Some(files) = std::env::var_os("KILN_UNIT_SYMBOLS_FILES") else { return };
    let (real, _) = compilers();
    for path in std::env::split_paths(&files) {
        let src = std::fs::read(&path).expect("read the program");
        let Ok(src) = String::from_utf8(src) else {
            println!("skipped, not UTF-8: {}", path.display());
            continue;
        };
        for r in &real {
            let Some(tu) = try_parse(&src, level_of(r.compiler), true).ok() else { continue };
            let Some(symbols) = try_nm(r, "listed", &src).ok() else { continue };
            let rows = unit_symbols(&tu.ast, r.compiler);
            let who = format!("{:?}{} {}", r.compiler.family, r.compiler.version, path.display());
            println!("unit {who}");
            let must = match r.compiler.family {
                Family::Clang => declared_names(&tu.ast, &rows),
                Family::Gnu => ok_names(&rows),
            };
            for n in must.difference(&symbols) {
                println!("no-symbol {who}: {n}");
            }
            for n in symbols.difference(&ok_names(&rows)).filter(|n| in_scope(n)) {
                println!("no-name {who}: {n}");
            }
            for (s, role, n) in &rows {
                if let (Subject::Decl(d), Err(reason)) = (s, n) {
                    let name = kiln_abi::mangle::decl_name(&tu.ast, *d);
                    println!("reason {who}: {reason:?} {role:?} {name}");
                }
            }
        }
    }
}
