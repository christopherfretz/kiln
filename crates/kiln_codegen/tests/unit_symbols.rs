//! The unit symbols (spec/abi.md "Unit symbols", WP-6773):
//! `kiln_abi::unit_symbols` names what the compilers name.
//!
//! The differential half compiles each program of [`CASES`] with
//! `clang++-19`, `clang++-22` and `g++` 13, 14 and 16, at `-O0`, reads the
//! object with `nm` and compares both ways: every `Ok` name is a symbol of
//! the object, byte for byte, and every symbol of a computed role is an
//! `Ok` name, but for those a case lists. A compiler that is missing is
//! counted and reported; `KILN_REQUIRE_LLVM=1` makes a missing `clang++`
//! a failure. `KILN_GCC` names one more `g++`.
//!
//! `KILN_UNIT_SYMBOLS_DUMP=1` prints the rows of every case.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use kiln_abi::layout::type_size_align;
use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{
    AbiFlags, Compiler, Family, Reason, Role, Subject, SymbolName, UnitSymbol, unit_symbols,
};
use kiln_abi::{Arch, Target};
use kiln_ast::Ast;
use kiln_ast::decl::DeclFlags;
use kiln_ast::ids::DeclId;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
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
        idle: &[],
        clang: &[],
        gnu: &[
            "_ZNK3BoxIiE2asIcEET_v",
        ],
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
            "_ZN1BIlEC1Ev",
            "_ZN1BIlED1Ev",
            "_ZN1IC1Ev",
            "_ZN1ID1Ev",
            "_ZN3Abs1pEv",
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
            "_ZN1DC2Ev",
            "_ZN1DD2Ev",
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
        gnu: &[
            "_ZL12own_constant",
            "_ZL3own",
            "_ZTWL3own",
        ],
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
        idle: &[],
        clang: &[
            "_ZZ7genericvENK3$_0clIiEEDaT_",
            "_ZZ7genericvENK3$_1clEi",
            "_ZZ4lateiENK3$_0clEi",
            "_ZZ4lateiENK3$_1clEi",
        ],
        gnu: &[
            "_Z5applyIZ3genIiEiT_EUliE_EiS1_",
            "_Z5applyIZ5outervEUliE0_EiT_",
            "_ZGVZZ2iniENKUliE_clEiE1x",
            "_ZNK1M1vMUliE_clEi",
            "_ZZ2iniENKUliE_clEi",
            "_ZZ3genIiEiT_ENKUliE_clEi",
            "_ZZ7genericvENKUlT_E_clIiEEDaS_",
            "_ZZ7genericvENKUliE_clEi",
            "_ZZ4lateiENKUliE0_clEi",
            "_ZZ4lateiENKUliE_clEi",
            "_ZZ5outervENKUliE0_clEi",
            "_ZZ5outervENKUliE_clEi",
            "_ZZZ2iniENKUliE_clEiE1x",
        ],
    },
];

/// Programs for the virtual tables, type descriptors, thunks, temporaries
/// and parameter objects.
const TABLES: &[Case] = &[
    Case {
        name: "tables and thunks",
        src: "
int sink(int);
struct A { virtual int f(int); int a; }; struct B { virtual int g(); virtual ~B(); int b; };
struct S : A, B { int f(int) override; int g() override; ~S(); }; int S::f(int) { return 1; } int S::g() { return 2; } S::~S() {}
struct V { virtual int v(); virtual int w(); int q; }; struct M1 : virtual V { int v() override; int m; }; struct M2 : virtual V { int n; };
struct D : M1, M2 { int v() override; int w() override; }; int M1::v() { return 1; } int D::v() { return 3; } int D::w() { return 4; }
struct R1 { virtual int x(); int r; }; struct R2 { virtual int y(); int s; }; struct RD : R1, R2 { int t; }; struct RV : virtual R1, virtual R2 { int u; };
struct C1 { virtual R2* c(); virtual R1& e(); }; struct C2 : C1 { RD* c() override; RV& e() override; }; RD* C2::c() { return 0; } RV& C2::e() { return *new RV; }
struct C3 : A, C1 { RD* c() override; RV& e() override; }; RD* C3::c() { return 0; } RV& C3::e() { return *new RV; }
struct C4 : A, virtual C1 { RD* c() override; RV& e() override; }; RD* C4::c() { return 0; } RV& C4::e() { return *new RV; }
template <class T> struct T1 : A, B { T t; int g() override { return 1; } }; template struct T1<int>;
template <class T> struct T2 : M1, B { T t; int v() override { return 1; } int g() override { return 2; } }; int use() { T2<long> t; return t.g(); }
",
        idle: &[
            "_Z4sinki",
            "_ZN1B1gEv",
            "_ZN1BD0Ev",
            "_ZN1BD1Ev",
            "_ZN2C11cEv",
            "_ZN2C11eEv",
            "_ZTT2M2",
            "_ZTV1A",
            "_ZTV2C1",
            "_ZTV2M2",
            "_ZTV2RD",
        ],
        clang: &[],
        gnu: &[],
    },
    // g++ makes the thunks that adjust the result of a pure function where
    // the function is defined, clang makes none.
    Case {
        name: "a pure covariant function",
        src: "
struct R { virtual R* me(); int r; }; struct A { int a; virtual void f(); };
struct U : A, R { U* me() override = 0; }; U* U::me() { return this; }
",
        idle: &[
            "_ZN1A1fEv",
            "_ZN1R2meEv",
            "_ZTV1A",
            "_ZTV1R",
            "_ZTV1U",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "pure covariant functions",
        src: "
struct R { virtual R* me(); int r; }; struct A { int a; virtual void f(); };
struct U : A, R { U* me() override = 0; }; U* U::me() { return this; }
struct W : U { W* me() override; }; W* W::me() { return this; }
struct V { virtual void x(); int v; }; struct VD : virtual V { int q; }; struct B { virtual V* c(); int b; };
struct X : A, B { VD* c() override = 0; }; VD* X::c() { return 0; } struct Y : A, virtual B { VD* c() override = 0; }; VD* Y::c() { return 0; }
struct R1 { virtual void x(); int r; }; struct R2 { virtual void y(); int r; }; struct R3 { virtual void z(); int r; }; struct RD : R1, R2, R3 {};
struct B1 { virtual R2* c(); int b; }; struct B2 { virtual R3* c(); int b; }; struct B3 { virtual R1* c(); int b; };
struct Z : B1, B2, B3 { RD* c() override = 0; }; RD* Z::c() { return 0; }
struct P { virtual ~P() = 0; virtual int g() = 0; virtual P* h() = 0; int b; }; P::~P() {} int P::g() { return 1; } P* P::h() { return this; }
struct Q : A, P { ~Q() = 0; int g() override = 0; Q* h() override = 0; }; Q::~Q() {} int Q::g() { return 1; } Q* Q::h() { return this; }
",
        idle: &[
            "_ZN1B1cEv",
            "_ZN1R2meEv",
            "_ZN1V1xEv",
            "_ZN2B11cEv",
            "_ZN2B21cEv",
            "_ZN2B31cEv",
            "_ZN2R11xEv",
            "_ZN2R21yEv",
            "_ZN2R31zEv",
            "_ZTT1Y",
            "_ZTT2VD",
            "_ZTV1A",
            "_ZTV1B",
            "_ZTV1P",
            "_ZTV1Q",
            "_ZTV1R",
            "_ZTV1U",
            "_ZTV1V",
            "_ZTV1X",
            "_ZTV1Y",
            "_ZTV1Z",
            "_ZTV2B1",
            "_ZTV2B2",
            "_ZTV2B3",
            "_ZTV2R1",
            "_ZTV2R2",
            "_ZTV2R3",
            "_ZTV2RD",
            "_ZTV2VD",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "local and unnamed classes",
        src: "
struct A { virtual int f(int); int a; }; struct B { virtual int g(); virtual ~B(); int b; };
namespace { struct N : A, B { int g() override { return 5; } }; } int un() { N n; B& b = n; return b.g(); }
int loc() { struct L : A, B { int g() override { return 5; } } n; B& b = n; return b.g(); }
inline int iloc() { struct L : A, B { int g() override { return 5; } } n; B& b = n; return b.g(); } int uil() { return iloc(); }
",
        idle: &[
            "_ZN1B1gEv",
            "_ZN1BD0Ev",
            "_ZN1BD1Ev",
        ],
        clang: &[],
        gnu: &[
            "_ZN12_GLOBAL__N_11N1gEv",
            "_ZN12_GLOBAL__N_11NC1Ev",
            "_ZN12_GLOBAL__N_11NC2Ev",
            "_ZN12_GLOBAL__N_11ND0Ev",
            "_ZN12_GLOBAL__N_11ND1Ev",
            "_ZN12_GLOBAL__N_11ND2Ev",
            "_ZTIN12_GLOBAL__N_11NE",
            "_ZTIZ3locvE1L",
            "_ZTIZ4ilocvE1L",
            "_ZTSN12_GLOBAL__N_11NE",
            "_ZTSZ3locvE1L",
            "_ZTSZ4ilocvE1L",
            "_ZTVN12_GLOBAL__N_11NE",
            "_ZTVZ3locvE1L",
            "_ZTVZ4ilocvE1L",
            "_ZThn16_N12_GLOBAL__N_11N1gEv",
            "_ZThn16_N12_GLOBAL__N_11ND0Ev",
            "_ZThn16_N12_GLOBAL__N_11ND1Ev",
            "_ZThn16_Z3locvEN1L1gEv",
            "_ZThn16_Z3locvEN1LD0Ev",
            "_ZThn16_Z3locvEN1LD1Ev",
            "_ZThn16_Z4ilocvEN1L1gEv",
            "_ZThn16_Z4ilocvEN1LD0Ev",
            "_ZThn16_Z4ilocvEN1LD1Ev",
            "_ZZ3locvEN1L1gEv",
            "_ZZ3locvEN1LC1Ev",
            "_ZZ3locvEN1LC2Ev",
            "_ZZ3locvEN1LD0Ev",
            "_ZZ3locvEN1LD1Ev",
            "_ZZ3locvEN1LD2Ev",
            "_ZZ4ilocvEN1L1gEv",
            "_ZZ4ilocvEN1LC1Ev",
            "_ZZ4ilocvEN1LC2Ev",
            "_ZZ4ilocvEN1LC5Ev",
            "_ZZ4ilocvEN1LD0Ev",
            "_ZZ4ilocvEN1LD1Ev",
            "_ZZ4ilocvEN1LD2Ev",
            "_ZZ4ilocvEN1LD5Ev",
        ],
    },
    Case {
        name: "key functions",
        src: "
struct K { virtual void key(); virtual void z() {} }; int uk() { K k; return sizeof(k); }
struct H { virtual void key(); int h; }; void H::key() {}
struct KV : virtual H { void key() override; virtual void own(); }; int ukv() { KV k; return k.h; }
template <class T> struct E { virtual void f() {} T t; }; extern template struct E<int>; int ue() { E<int> e; return e.t; }
",
        idle: &[
            "_ZN1EIiE1fEv",
            "_ZN1K1zEv",
            "_ZN1K3keyEv",
            "_ZN2KV3keyEv",
            "_ZN2KV3ownEv",
            "_ZTT2KV",
            "_ZTv0_n24_N2KV3keyEv",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "type descriptors",
        src: "
namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }
struct Plain { int a; }; union U { int a; }; struct Base { }; struct One : Base { }; struct Two : Base, Plain { };
namespace n { struct In { struct Deep { }; }; } template <class T> struct Of { T t; }; template <class T> struct Vb : virtual T { };
struct Never { int a; };
const std::type_info* all[] = { &typeid(Plain), &typeid(U), &typeid(One), &typeid(Two), &typeid(n::In::Deep), &typeid(Of<n::In>), &typeid(Of<Of<int*>>), &typeid(Vb<Plain>) };
void thrown() { throw n::In(); }
",
        idle: &[
            "_ZNSt9type_infoD0Ev",
            "_ZNSt9type_infoD1Ev",
            "_ZNSt9type_infoD2Ev",
            "_ZTT2VbI5PlainE",
            "_ZTV2VbI5PlainE",
            "_ZTVSt9type_info",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "descriptors of other types",
        src: "
namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }
struct S { int a; }; enum E { e }; namespace n { enum class F : short { f }; struct Inc; } template <class T> struct Of { };
const std::type_info* named[] = { &typeid(int), &typeid(const S*), &typeid(S**), &typeid(E), &typeid(n::F&), &typeid(const n::F), &typeid(n::Inc*), &typeid(Of<int*>**), &typeid(void*), &typeid(decltype(nullptr)) };
template <class T> const std::type_info* of() { return &typeid(T); }
const std::type_info* p = of<long*>();
const std::type_info* q = &typeid(e + 1u);
void thrown(int k) { if (k) throw &k; try { throw 1.5f; } catch (const Of<E>*) { } catch (n::F&) { } catch (unsigned char) { } catch (...) { } }
",
        idle: &[
            "_ZNSt9type_infoD0Ev",
            "_ZNSt9type_infoD1Ev",
            "_ZNSt9type_infoD2Ev",
            "_ZTVSt9type_info",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "descriptors of functions, arrays and members",
        src: "
namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }
struct S { int a; }; enum E { e }; namespace { enum G { g }; }
const std::type_info* named[] = { &typeid(int S::*), &typeid(void (S::*)(int) const), &typeid(S(*)(E)), &typeid(int[3]), &typeid(S[]), &typeid(void() noexcept), &typeid(void (*)() noexcept), &typeid(G*) };
",
        idle: &[
            "_ZNSt9type_infoD0Ev",
            "_ZNSt9type_infoD1Ev",
            "_ZNSt9type_infoD2Ev",
            "_ZTVSt9type_info",
        ],
        clang: &["_ZTIFvvE","_ZTSFvvE",],
        gnu: &["_ZTIA3_i","_ZTIA_1S","_ZTIDoFvvE","_ZTIF1S1EE","_ZTIFviE","_ZTIFvvE","_ZTIM1SKFviE","_ZTIM1Si","_ZTIN12_GLOBAL__N_11GE","_ZTIPDoFvvE","_ZTIPF1S1EE","_ZTIPN12_GLOBAL__N_11GE","_ZTSA3_i","_ZTSA_1S","_ZTSDoFvvE","_ZTSF1S1EE","_ZTSFviE","_ZTSFvvE","_ZTSM1SKFviE","_ZTSM1Si","_ZTSN12_GLOBAL__N_11GE","_ZTSPDoFvvE","_ZTSPF1S1EE","_ZTSPN12_GLOBAL__N_11GE",],
    },
    Case {
        name: "temporaries",
        src: "
int sink(int); extern int gi;
struct A { int v; ~A(); A(int); }; struct P { const int& x; const int& y; }; struct Agg { const A& a; int z; };
const int& r1 = -gi; static const int& r2 = 4; inline const int& r3 = gi + 3; constexpr const int& r4 = 7; inline constexpr const int& r5 = 8;
P p1 = { 1, 2 }; P p2 = { gi + 1, gi + 2 }; const Agg ag = { A(3), 4 };
namespace n { const A& na = A(2); extern const int& ex; const int& ex = 5; } struct SM { static const int& sm; static inline const int& si = 6; }; const int& SM::sm = 9;
template <class T> const T& vt = 3; int f() { static const int& s = 5; static const A& t = A(1); const int& au = 3; static thread_local const int& tl = 2; return s + t.v + au + tl + vt<int> + vt<long> + r2 + r3 + r4 + r5 + p1.x + SM::si; }
inline int g() { { static const int& s = 5; sink(s); } { static const int& s = 6; return s; } } int ug() { return g(); }
",
        idle: &[
            "_Z2vtIiE",
            "_Z2vtIlE",
            "_ZGR2r5_",
            "_ZGR2vtIiE_",
            "_ZGR2vtIlE_",
            "_ZGRL2r2_",
            "_ZGRL2ag_",
            "_ZGRN2SM2siE_",
            "_ZGRZ1gvE1s_",
            "_ZGRZ1gvE1s_0_",
            "_ZL2r2",
            "_ZL2ag",
            "_ZN1AC2Ei",
            "_ZN1AD2Ev",
            "_ZN2SM2siE",
            "_ZZ1gvE1s",
            "_ZZ1gvE1s_0",
            "r5",
        ],
        clang: &[],
        gnu: &[
            "_ZGRL2r2_",
            "_ZGRL2ag_",
            "_ZL2r2",
            "_ZL2ag",
        ],
    },
    Case {
        name: "several temporaries",
        src: "
struct A1 { char c[1]; }; struct A2 { char c[2]; }; struct A3 { char c[3]; };
extern int gi; struct D1 { char c[1]; D1(); ~D1(); }; struct D2 { char c[2]; D2(); ~D2(); }; struct D3 { char c[3]; D3(); ~D3(); };
struct P { const A1& a; const A2& b; const A3& c; }; struct DP { const D1& a; const D2& b; const D3& c; };
P p = { A1{ { 1 } }, A2{ { 1, 2 } }, A3{ { 1, 2, 3 } } }; DP dp = { D1(), D2(), D3() };
struct M { const A1& a; int x; const D2& b; const A3& c; }; M m = { A1{ { 1 } }, gi, D2(), A3{ { 1, 2, 3 } } };
constexpr P cp = { A1{ { 1 } }, A2{ { 1, 2 } }, A3{ { 1, 2, 3 } } }; const void* ucp = &cp; inline P ip = { A1{ { 1 } }, A2{ { 1, 2 } }, A3{ { 1, 2, 3 } } }; const void* uip = &ip; template <class T> P tp = { A1{ { 1 } }, A2{ { 1, 2 } }, A3{ { 1, 2, 3 } } }; const void* utp = &tp<int>;
P f() { static P sp = { A1{ { 1 } }, A2{ { 1, 2 } }, A3{ { 1, 2, 3 } } }; return sp; }
",
        idle: &[
            "_ZN2D1C2Ev",
            "_ZN2D1D2Ev",
            "_ZN2D2C2Ev",
            "_ZN2D2D2Ev",
            "_ZN2D3C2Ev",
            "_ZN2D3D2Ev",
        ],
        clang: &[],
        gnu: &[
            "_ZGRL2cp0_",
            "_ZGRL2cp1_",
            "_ZGRL2cp_",
            "_ZL2cp",
        ],
    },
    Case {
        name: "parameter objects",
        src: "
struct A { int x; int y; }; struct E { }; struct Z { int x = 0; int y = 0; long z = 0; }; struct S { char s[4]; }; struct F { const int* p; bool b; }; int gi; enum class C { a, b }; struct G { C c; A a; };
struct Pb { int a; constexpr Pb(int x) : a(x) {} constexpr ~Pb() {} };
template <A a> const A* fa() { return &a; } template <Z a> const Z* fz() { return &a; } template <E a> const E* fe() { return &a; } template <S a> const S* fs() { return &a; } template <F a> const F* ff() { return &a; } template <G a> const G* fg() { return &a; } template <Pb a> const Pb* fp() { return &a; }
template <A a> struct Ho { static const A* g() { return &a; } };
const void* u[] = { fa<A{1,2}>(), fa<A{1,0}>(), fa<A{0,0}>(), fa<A{0,3}>(), fa<A{-1,3}>(), fz<Z{}>(), fz<Z{1,0,2}>(), fe<E{}>(), fs<S{\"ab\"}>(), fs<S{\"\"}>(), ff<F{&gi,true}>(), ff<F{nullptr,false}>(), fg<G{C::b,{1,2}}>(), fp<Pb{4}>(), fp<Pb{0}>(), Ho<A{1,2}>::g() };
",
        idle: &[
            "_ZN2PbC1Ei",
            "_ZN2PbC2Ei",
            "_ZN2PbC5Ei",
            "_ZN2PbD1Ev",
            "_ZN2PbD2Ev",
            "_ZN2PbD5Ev",
        ],
        clang: &[],
        gnu: &[
            "_Z2faIXtl1AEEEPKS0_v",
            "_Z2faIXtl1ALi0ELi3EEEEPKS0_v",
            "_Z2faIXtl1ALi1EEEEPKS0_v",
            "_Z2faIXtl1ALi1ELi2EEEEPKS0_v",
            "_Z2faIXtl1ALin1ELi3EEEEPKS0_v",
            "_Z2feIXtl1EEEEPKS0_v",
            "_Z2ffIXtl1FEEEPKS0_v",
            "_Z2ffIXtl1FadL_Z2giELb1EEEEPKS0_v",
            "_Z2fgIXtl1GL1C1Etl1ALi1ELi2EEEEEPKS0_v",
            "_Z2fpIXtl2PbEEEPKS0_v",
            "_Z2fpIXtl2PbLi4EEEEPKS0_v",
            "_Z2fsIXtl1SEEEPKS0_v",
            "_Z2fsIXtl1StlA4_cLc97ELc98EEEEEPKS0_v",
            "_Z2fzIXtl1ZEEEPKS0_v",
            "_Z2fzIXtl1ZLi1ELi0ELl2EEEEPKS0_v",
            "_ZN2HoIXtl1ALi1ELi2EEEE1gEv",
            "_ZTAXtl1FEE",
            "_ZTAXtl1FadL_Z2giELb1EEE",
            "_ZTAXtl1SEE",
            "_ZTAXtl1StlA4_cLc97ELc98EEEE",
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
    parse_as(
        src,
        &ParseOptions { clang_compat: level, static_init_facts, ..ParseOptions::default() },
    )
}

fn parse_as(src: &str, opts: &ParseOptions) -> Result<ParsedTu, Vec<String>> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    let errors: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if errors.is_empty() { Ok(tu) } else { Err(errors) }
}

fn text(n: &SymbolName) -> String {
    n.as_bytes().escape_ascii().to_string()
}

/// The names that must be symbols: not those of the functions the compiler
/// declares by itself, which are emitted when they are used; but the thunks
/// of an implicit destructor and the parameter objects, which are implicit
/// declarations.
fn declared_names(ast: &Ast, rows: &[UnitSymbol]) -> BTreeSet<String> {
    let implicit =
        |s: Subject| matches!(s, Subject::Decl(d) if ast.decls.get(d).has(DeclFlags::IMPLICIT));
    let made = |r: &Role| matches!(r, Role::Thunk { .. } | Role::TemplateParameterObject);
    rows.iter()
        .filter(|(s, r, _)| !implicit(*s) || made(r))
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
    Ok(sized_nm(real, name, src)?.into_keys().collect())
}

/// The symbols of the object, each with its size (0: it has none).
fn sized_nm(real: &Real, name: &str, src: &str) -> Result<BTreeMap<String, u64>, String> {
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
    let out = Command::new("nm").arg("-S").arg(&o).output().expect("run nm");
    assert!(out.status.success(), "nm: {}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&o);
    // `<address or blanks> [<size> ]<type> <name>`.
    let symbol = |l: &[u8]| {
        let size = l.get(17..33).and_then(|b| std::str::from_utf8(b).ok());
        let size = size.and_then(|s| u64::from_str_radix(s, 16).ok());
        let name = l.get(if size.is_some() { 36 } else { 19 }..)?;
        Some((name.escape_ascii().to_string(), size.unwrap_or(0)))
    };
    Ok(out.stdout.split(|&b| b == b'\n').filter_map(symbol).collect())
}

/// Whether `n` is a symbol of the program: not the compiler's own (`_Z41`:
/// `__static_initialization_and_destruction_0`), the runtime's, nor an
/// allocation function, which have no declaration of the program.
fn in_scope(n: &str) -> bool {
    n.starts_with("_Z")
        && !n.starts_with("_Z41")
        && !n.starts_with("_ZTVN10__cxxabiv1")
        && !matches!(n, "_Znwm" | "_ZdlPvm" | "_ZdlPv" | "_ZSt9terminatev")
}

/// Whether `n` names a type descriptor, which every class has a name for
/// whether or not the program needs it.
fn is_descriptor(n: &str) -> bool {
    n.starts_with("_ZTI") || n.starts_with("_ZTS")
}

/// Compares the `Ok` names of `rows` with the symbols of an object, both
/// ways. An `Ok` name of a type descriptor may be no symbol.
fn disagreements(
    who: &str,
    ast: &Ast,
    rows: &[UnitSymbol],
    symbols: &BTreeSet<String>,
    idle: &[&str],
    unanswered: &[&str],
    bad: &mut Vec<String>,
) {
    for n in declared_names(ast, rows).difference(symbols) {
        if !is_descriptor(n) && !idle.contains(&n.as_str()) {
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
        for case in CASES.iter().chain(TABLES) {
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
            disagreements(&who, &tu.ast, &rows, &symbols, case.idle, unanswered, &mut bad);
        }
    }
    eprintln!(
        "unit symbols: {compared} names compared with {:?}; {} missing: {missing:?}",
        real.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(),
        missing.len()
    );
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
        for case in CASES.iter().chain(TABLES) {
            let mut tu = parse(case.src, level);
            let rows = unit_symbols(&tu.ast, Compiler::clang(level));
            let symbols = kiln_symbols(&mut tu, level);
            let who = format!("kiln at {level}, {}", case.name);
            disagreements(&who, &tu.ast, &rows, &symbols, case.idle, case.clang, &mut bad);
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
        name: "parameter object with a bit-field",
        src: "
struct Bf { int a : 3; };
template <Bf v> const Bf* object() { return &v; }
const Bf* p = object<Bf{1}>();
",
        clang: "_ZTAXtl2BfLi1EEE",
        gnu: &[
            (13, "_ZTAXtl2BfLa1EEE"),
            (14, "_ZTAXtl2BfLa1EEE"),
            (16, "_ZTAXtl2BfLa1EEE"),
        ],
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
    let src = "int g(int (*)(int)) { return 1; }";
    let got = answers_in(src, Compiler::gnu(14), "g");
    assert_eq!(got, [(Role::Declaration, Err(Reason::NotModelled))]);
    let got = answers_in(src, Compiler::clang(22), "g");
    assert_eq!(got, [(Role::Declaration, Ok("_Z1gPFiiE".to_owned()))]);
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

/// The rows of a role, in order.
fn rows_of(src: &str, compiler: Compiler, role: fn(&Role) -> bool) -> Vec<Answer> {
    unit_symbols(&parse(src, level_of(compiler)).ast, compiler)
        .into_iter()
        .filter(|(_, r, _)| role(r))
        .map(|(_, r, n)| (r, n.map(|n| text(&n))))
        .collect()
}

type Answer = (Role, Result<String, Reason>);

/// One row per thunk, with its place, and one without a place for a
/// function that has none. For a covariant override in a second base g++
/// makes a thunk more, which adjusts the result alone.
#[test]
fn a_thunk_has_a_place() {
    let src = "
struct R1 { virtual int x(); }; struct R2 { virtual int y(); }; struct RD : R1, R2 {};
struct A { virtual int f(); int a; }; struct C { virtual R2* c(); virtual ~C(); int d; };
struct S : A, C { int f() override; RD* c() override; ~S(); };
";
    let thunk = |r: &Role| matches!(r, Role::Thunk { .. });
    let named = |slot, n: &str| (Role::Thunk { slot: Some(slot) }, Ok(n.to_owned()));
    let none = (Role::Thunk { slot: None }, Err(Reason::NoSymbol));
    for v in [13, 14, 16, 19, 22] {
        let clang = v > 16;
        let compiler = if clang { Compiler::clang(v) } else { Compiler::gnu(v) };
        let rows = rows_of(src, compiler, thunk);
        // `x`, `y`, `f`, `c` and `~C` have none, nor has `S::f`.
        assert_eq!(rows[..6], vec![none.clone(); 6], "{v}");
        let mut want = vec![named(0, "_ZTchn16_h8_N1S1cEv")];
        if !clang {
            want.push(named(1, "_ZTch0_h8_N1S1cEv"));
        }
        want.push(named(0, "_ZThn16_N1SD1Ev"));
        want.push(named(1, "_ZThn16_N1SD0Ev"));
        assert_eq!(rows[6..], want, "{v}");
    }
}

/// A construction virtual table has the bases that lead to it.
#[test]
fn a_construction_vtable_has_its_base_path() {
    let src = "
struct V { virtual int v(); int q; }; struct M : virtual V { int m; }; struct N : M { int n; };
struct D : N, virtual V { int d; };
";
    for (compiler, level) in
        [(Compiler::clang(19), 19), (Compiler::clang(22), 22), (Compiler::gnu(13), 22)]
    {
        let tu = parse(src, level);
        let rows = unit_symbols(&tu.ast, compiler);
        let mut got = Vec::new();
        for (s, r, n) in &rows {
            let (Role::ConstructionVtable { base_path }, Subject::Decl(d)) = (r, s) else {
                continue;
            };
            let name = |d| kiln_abi::mangle::decl_name(&tu.ast, d);
            let path = base_path
                .as_ref()
                .map(|p| p.iter().map(|&b| name(b)).collect::<Vec<_>>().join("."));
            got.push(format!("{} {path:?} {:?}", name(*d), n.as_ref().map(text)));
        }
        let want = [
            "M None Err(NoSymbol)",
            "N Some(\"M\") Ok(\"_ZTC1N0_1M\")",
            "D Some(\"N\") Ok(\"_ZTC1D0_1N\")",
            "D Some(\"N.M\") Ok(\"_ZTC1D0_1M\")",
        ];
        assert_eq!(got, want, "{compiler:?}");
    }
}

/// The array a pointer among the named types points to: the compilers drop
/// the qualifiers of its elements, kiln keeps them.
#[test]
fn the_descriptor_of_an_array_of_qualified_elements() {
    let src = "
namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }
const std::type_info* p = &typeid(const int (*)[3]);
";
    let descriptor = |r: &Role| *r == Role::Typeinfo;
    let (real, _) = compilers();
    for r in &real {
        let symbols = nm(r, "array of const", src);
        assert!(symbols.contains("_ZTIA3_i") && !symbols.contains("_ZTIA3_Ki"), "{}", r.command);
        let got: Vec<_> =
            rows_of(src, r.compiler, descriptor).into_iter().map(|(_, n)| n).collect();
        assert!(got.contains(&Err(Reason::KnownDivergence)), "{}: {got:?}", r.command);
        assert!(!got.contains(&Ok("_ZTIA3_Ki".to_owned())), "{}: {got:?}", r.command);
    }
}

/// A construction virtual table whose base the class's own name mentions:
/// clang 19 writes the base's name out, the others and kiln abbreviate it.
#[test]
fn a_construction_table_of_a_base_that_is_an_argument() {
    let src = "
struct V { virtual ~V(); int v; }; V::~V() {}
struct Y : virtual V { int y; };
namespace n { template <class T> struct P : virtual V { T t; }; }
template <class T> struct D : T { int d; }; D<Y> d1; D<n::P<int>> d2;
template <class T> struct E : n::P<T> {}; E<n::P<int>> e;
struct S0_ : virtual V {}; struct x_S0_ : S0_ {}; x_S0_ x;
";
    let table = |r: &Role| matches!(r, Role::ConstructionVtable { base_path: Some(_) });
    let sorted = |c| {
        let mut names: Vec<_> = rows_of(src, c, table).into_iter().map(|(_, n)| n).collect();
        names.sort_by_key(|n| n.clone().ok());
        names
    };
    let ok = |n: &str| Ok(n.to_owned());
    let same = [ok("_ZTC1EIN1n1PIiEEE0_NS1_IS2_EE"), ok("_ZTC5x_S0_0_3S0_")];
    let short = [ok("_ZTC1DI1YE0_S0_"), ok("_ZTC1DIN1n1PIiEEE0_S2_")];
    // clang 19 writes `NS1_IS2_EE` too: a substitution is enough to doubt.
    let apart = vec![Err(Reason::KnownDivergence); 3];
    assert_eq!(sorted(Compiler::clang(19)), [apart, vec![ok("_ZTC5x_S0_0_3S0_")]].concat());
    let (real, _) = compilers();
    for c in [Compiler::clang(22), Compiler::gnu(13), Compiler::gnu(14), Compiler::gnu(16)] {
        assert_eq!(sorted(c), [short.to_vec(), same.to_vec()].concat(), "{c:?}");
    }
    for r in &real {
        let symbols = nm(r, "construction tables", src);
        let written = r.compiler == Compiler::clang(19);
        for n in ["_ZTC1DI1YE0_1Y", "_ZTC1DIN1n1PIiEEE0_NS1_IiEE"] {
            assert_eq!(symbols.contains(n), written, "{}: {n}", r.command);
        }
        for n in short.iter().flatten() {
            assert_eq!(symbols.contains(n), !written, "{}: {n}", r.command);
        }
        for n in same.iter().flatten() {
            assert!(symbols.contains(n), "{}: {n}", r.command);
        }
    }
}

/// A program whose variables all have a proven initializer.
struct Proven {
    name: &'static str,
    src: &'static str,
    /// Every `_ZGR` symbol an object defines, with its size, which tells the
    /// temporaries of a variable apart.
    temporaries: &'static [(&'static str, u64)],
}

/// The shapes for which temporaries are answered. All five compilers write
/// these symbols.
const PROVEN: &[Proven] = &[
    Proven {
        name: "reference to a scalar",
        src: "
extern int g, h; struct S { int m; }; extern S o; enum E { e };
const long& a1 = 2L; const int& a2(3); const int& a3{4}; const float& a4 = 1.5f; const char& a5 = 'c'; const bool& a6 = true;
const char* const& a7 = \"ab\"; const decltype(nullptr)& a8 = nullptr; const long& a9 = g; const long& b1 = o.m; const long& b2 = (5);
const int& b3 = -g; const int& b4 = g + h; const long& b5 = e; int&& b6 = 6; const int* const& b7 = &g; const auto& b8 = 7;
",
        temporaries: &[
            ("_ZGR2a1_", 8),
            ("_ZGR2a2_", 4),
            ("_ZGR2a3_", 4),
            ("_ZGR2a4_", 4),
            ("_ZGR2a5_", 1),
            ("_ZGR2a6_", 1),
            ("_ZGR2a7_", 8),
            ("_ZGR2a8_", 8),
            ("_ZGR2a9_", 8),
            ("_ZGR2b1_", 8),
            ("_ZGR2b2_", 8),
            ("_ZGR2b3_", 4),
            ("_ZGR2b4_", 4),
            ("_ZGR2b5_", 8),
            ("_ZGR2b6_", 4),
            ("_ZGR2b7_", 8),
            ("_ZGR2b8_", 4),
        ],
    },
    Proven {
        name: "reference to an object",
        src: "
extern int g; struct A { int x; char c[5]; }; struct K { short s[3]; K(int); K(int, int); ~K(); }; struct B : A { long l; };
const A& a1 = A{ g, { 1, 2, 3, 4, 5 } }; const A& a2 = { 1, { 1, 2, 3, 4, 5 } }; const A a0{}; const A& a3 = A(a0);
const K& k1 = K(3); const K& k2 = K(1, 2); const K& k3 = { 4, 5 }; const K& k4 = K{ 6 }; const K& k5 = 7; K&& k6 = K(8);
const int (&r)[3] = { 1, 2, 3 }; const B& b = B{ { 1, { 1, 2, 3, 4, 5 } }, 2 };
",
        temporaries: &[
            ("_ZGR1b_", 24),
            ("_ZGR1r_", 12),
            ("_ZGR2a1_", 12),
            ("_ZGR2a2_", 12),
            ("_ZGR2a3_", 12),
            ("_ZGR2k1_", 6),
            ("_ZGR2k2_", 6),
            ("_ZGR2k3_", 6),
            ("_ZGR2k4_", 6),
            ("_ZGR2k5_", 6),
            ("_ZGR2k6_", 6),
        ],
    },
    Proven {
        name: "reference by its variable",
        src: "
struct SM { static const long& s; static inline const int& i = 6; }; const long& SM::s = 9; const void* u1 = &SM::i;
template <class T> const T& t = T{ 3 }; struct A { long l[3]; }; template <> const A& t<A> = A{ { 1, 2, 3 } };
template <class T> const long& n = 4L; const void* u2[] = { &n<int>, &n<A>, &t<A> };
namespace n1 { inline const int& i = 1; const void* u3 = &i; thread_local const int& tl = 2; }
int f() { static const long& s = 5L; static thread_local const int& tl = 2; return s + tl + n1::tl; }
",
        temporaries: &[
            ("_ZGR1nI1AE_", 8),
            ("_ZGR1nIiE_", 8),
            ("_ZGR1tI1AE_", 24),
            ("_ZGRN2SM1iE_", 4),
            ("_ZGRN2SM1sE_", 8),
            ("_ZGRN2n11iE_", 4),
            ("_ZGRN2n12tlE_", 4),
            ("_ZGRZ1fvE1s_", 8),
            ("_ZGRZ1fvE2tl_", 4),
        ],
    },
    Proven {
        name: "initializer list",
        src: "
namespace std { template <class E> class initializer_list { const E* b; decltype(sizeof 0) n; constexpr initializer_list(const E* x, decltype(sizeof 0) y) : b(x), n(y) {} public: constexpr initializer_list() : b(0), n(0) {} int size() const { return n; } }; }
extern int g; struct A { int x; int y; }; struct K { short s[3]; K(int); };
std::initializer_list<int> l1 = { 1, g, 3 }; std::initializer_list<A> l2{ { 1, 2 }, A{ 3, 4 } }; std::initializer_list<K> l3 = { 1, K(2) }; auto l4 = { 1L, 2L };
std::initializer_list<int> l5 = std::initializer_list<int>{ 1, 2, 3, 4, 5 };
const std::initializer_list<int>& r1 = { 1, 2, 3 }; std::initializer_list<A>&& r2 = { { 1, 2 } };
int f() { static std::initializer_list<int> s = { 1, 2 }; return s.size(); }
",
        temporaries: &[
            ("_ZGR2l1_", 12),
            ("_ZGR2l2_", 16),
            ("_ZGR2l3_", 12),
            ("_ZGR2l4_", 16),
            ("_ZGR2l5_", 20),
            ("_ZGR2r10_", 12),
            ("_ZGR2r1_", 16),
            ("_ZGR2r20_", 8),
            ("_ZGR2r2_", 16),
            ("_ZGRZ1fvE1s_", 8),
        ],
    },
    Proven {
        name: "list of an aggregate",
        src: "
extern int g; struct A2 { char c[2]; }; struct A3 { char c[3]; }; struct K { short s[3]; K(int); ~K(); };
struct R { const A2& a; int x; const A3& b; const K& k; }; R r1 = { A2{ { 1, 2 } }, g, { { 1, 2, 3 } }, 4 }; R r2{ { { 1, 2 } }, 5, A3{ { 1, 2, 3 } }, K(6) };
struct S { int a[2]; A2 v; const A3& b; const int& g; long&& l; }; S s1 = { { 1, 2 }, { { 1, 2 } }, { { 1, 2, 3 } }, g, 7L };
S s3 = { .a = { 1, 2 }, .v = { { 1, 2 } }, .b = { { 1, 2, 3 } }, .g = 3, .l = 7L };
template <class T> R t = { { { 1, 2 } }, 1, { { 1, 2, 3 } }, T(4) }; const void* u[] = { &r2, &t<K> };
struct M { static R m; }; R M::m = { { { 1, 2 } }, 5, { { 1, 2, 3 } }, 6 };
int f() { static S s = { { 1, 2 }, { { 1, 2 } }, { { 1, 2, 3 } }, 3, 7L }; return s.g; }
",
        temporaries: &[
            ("_ZGR1tI1KE0_", 3),
            ("_ZGR1tI1KE1_", 6),
            ("_ZGR1tI1KE_", 2),
            ("_ZGR2r10_", 3),
            ("_ZGR2r11_", 6),
            ("_ZGR2r1_", 2),
            ("_ZGR2s10_", 8),
            ("_ZGR2s1_", 3),
            ("_ZGR2s30_", 4),
            ("_ZGR2s31_", 8),
            ("_ZGR2s3_", 3),
            ("_ZGR2r20_", 3),
            ("_ZGR2r21_", 6),
            ("_ZGR2r2_", 2),
            ("_ZGRN1M1mE0_", 3),
            ("_ZGRN1M1mE1_", 6),
            ("_ZGRN1M1mE_", 2),
            ("_ZGRZ1fvE1s0_", 4),
            ("_ZGRZ1fvE1s1_", 8),
            ("_ZGRZ1fvE1s_", 3),
        ],
    },
];

/// The answers for the proven shapes, by all five compilers: each symbol
/// the object defines is answered, and is the temporary of that number.
#[test]
fn the_temporaries_of_a_proven_initializer() {
    let (real, _) = compilers();
    for p in PROVEN {
        let want: BTreeMap<_, _> = p.temporaries.iter().map(|&(n, s)| (n.to_owned(), s)).collect();
        for v in [13, 14, 16, 19, 22] {
            let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
            let mut answered = BTreeMap::new();
            for (d, n) in temporaries_of(p.src, compiler) {
                let n = n.unwrap_or_else(|e| panic!("{}: {e:?} for {compiler:?}", p.name));
                assert_eq!(answered.insert(n, d), None, "{}", p.name);
            }
            assert_eq!(answered, want, "{} for {compiler:?}", p.name);
        }
        for r in &real {
            let mut symbols = sized_nm(r, p.name, p.src).unwrap_or_else(|e| panic!("{e}"));
            symbols.retain(|n, _| n.starts_with("_ZGR"));
            assert_eq!(symbols, want, "{} by {}", p.name, r.command);
        }
    }
}

/// The temporaries of `src`, but for those of a template's pattern: the size
/// of each, and the answer.
fn temporaries_of(src: &str, compiler: Compiler) -> Vec<(u64, Result<String, Reason>)> {
    let tu = parse(src, level_of(compiler));
    let ast = &tu.ast;
    let size = |subject: &Subject, index| {
        let extended = |&t: &DeclId| {
            ast.decls.lifetime_extended(t).is_some_and(|l| {
                Subject::Decl(ast.first(l.extending)) == *subject && l.mangling_index == index
            })
        };
        let t = ast.decls.ids().find(extended).expect("the temporary of the row");
        type_size_align(ast, ast.decls.get(t).ty().unwrap(), &Target::for_arch(Arch::X86_64)).size
    };
    unit_symbols(ast, compiler)
        .into_iter()
        .filter_map(|(d, r, n)| match r {
            Role::ReferenceTemporary { index } if n != Err(Reason::Dependent) => {
                Some((size(&d, index), n.map(|n| text(&n))))
            }
            _ => None,
        })
        .collect()
}

/// Checks that no temporary of `src` is answered, for any compiler.
fn refused(name: &str, src: &str) {
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let rows = temporaries_of(src, compiler);
        assert!(!rows.is_empty(), "{name}: no temporary");
        for (_, n) in rows {
            assert_eq!(n, Err(Reason::KnownDivergence), "{name} for {compiler:?}");
        }
    }
}

/// Initializers one step from a proven shape. Each has one thing the walk
/// does not know, and every temporary of the variable is refused for it.
const NOT_PROVEN: &[(&str, &str)] = &[
    // A reference.
    ("a conditional", "extern int k; const int& r = k ? 1 : 2;"),
    ("a comma", "extern int k; const int& r = (k++, 1);"),
    ("a call", "int f(); const int& r = f();"),
    ("a member call", "struct S { int f(); }; extern S s; const int& r = s.f();"),
    ("a conversion function", "struct S { operator int(); }; extern S s; const int& r = s;"),
    ("a cast in C's form", "extern int k; const long& r = (long)k;"),
    ("a static cast", "extern int k; const long& r = static_cast<long>(k);"),
    ("a functional cast to a scalar", "extern int k; const long& r = long(k);"),
    ("a size", "const unsigned long& r = sizeof(int);"),
    ("a closure", "const auto& r = [] { return 1; };"),
    ("a default argument", "struct K { K(int = 1); }; const K& r = K();"),
    ("a temporary argument", "struct K { K(const int&); }; const K& r = K(1);"),
    ("a base of the temporary", "struct B { int b; }; struct D : B {}; const B& r = D{ { 1 } };"),
    ("a virtual base", "struct B { int b; }; struct D : virtual B { D(int); }; const B& r = D(1);"),
    ("a member of the temporary", "struct A { int x; }; const int& r = A{ 1 }.x;"),
    ("a parenthesized aggregate", "struct A { int x; }; const A& r = A(1);"),
    ("an unnamed member", "struct A { int x; int y; }; const A& r = A{ 1 };"),
    ("a default member initializer", "struct A { int x = 1; }; const A& r = A{};"),
    ("a reference member", "extern int k; struct A { const int& r; }; const A& r = A{ k };"),
    (
        "a reference in a member",
        "extern int k; struct A { const int& r; }; struct N { A a; }; const N& r = N{ { k } };",
    ),
    (
        "a reference in a base",
        "extern int k; struct A { const int& r; }; struct N : A {}; const N& r = N{ { k } };",
    ),
    ("a bound reference member", "struct A { const int& r; }; const A& r = A{ 1 };"),
    ("an array of classes", "struct A { int x; }; const A (&r)[2] = { { 1 }, { 2 } };"),
    (
        "a nested array of classes",
        "struct A { int x; }; const A (&r)[1][2] = { { { 1 }, { 2 } } };",
    ),
    // An initializer list.
    ("a conditional element", "extern int k; std::initializer_list<int> l = { 1, k ? 1 : 2 };"),
    (
        "a conditional element of a bound list",
        "extern int k; const std::initializer_list<int>& l = { 1, k ? 1 : 2 };",
    ),
    (
        "a reference in an element",
        "extern int k; struct A { const int& r; }; std::initializer_list<A> l = { { k } };",
    ),
    (
        "a list of lists",
        "std::initializer_list<std::initializer_list<int>> l = { { 1, 2 }, { 3 } };",
    ),
    // The list of an aggregate.
    ("a class prvalue", "struct R { int x; const long& l; }; R r = R{ 1, 2L };"),
    ("a base class", "struct E { int e; }; struct R : E { const long& l; }; R r = { { 1 }, 2L };"),
    (
        "a conditional member",
        "extern int k; struct R { int x; const long& l; }; R r = { k ? 1 : 2, 2L };",
    ),
    (
        "a conditional temporary",
        "extern int k; struct R { const int& x; const long& l; }; R r = { k ? 1 : 2, 2L };",
    ),
    (
        "a member with a reference",
        "extern int k; struct A { const int& r; }; struct R { A a; const long& l; }; R r = { { k }, 2L };",
    ),
    (
        "a member that is an array of classes",
        "struct A { int x; }; struct R { A a[1]; const long& l; }; R r = { { { 1 } }, 2L };",
    ),
    (
        "a reference member's reference member",
        "extern int k; struct A { const int& r; }; struct R { const A& a; const long& l; }; R r = { A{ k }, 2L };",
    ),
    (
        "a last member without an element",
        "struct K { K(); }; struct R { const long& l; K k; }; R r = { 2L };",
    ),
    (
        "a member without an element",
        "struct K { K(); }; struct R { const long& l; K k; const int& i; }; R r = { .l = 2L, .i = 3 };",
    ),
    ("a scalar without an element", "struct R { const long& l; int x; }; R r = { 2L };"),
    ("a member's default", "struct R { const long& l; int x = 1; }; R r = { 2L };"),
    (
        "a member's default temporary",
        "struct R { const long& l; const int& x = 1; }; R r = { 2L };",
    ),
    (
        "members without their braces",
        "struct A { char c[2]; }; struct R { int a[2]; A v; const long& l; }; R r = { 1, 2, 3, 4, 7L };",
    ),
    (
        "designators out of order",
        "struct R { const long& l; const int& x; }; R r = { .x = 1, .l = 2L };",
    ),
    (
        "a list of a macro",
        "#define L { 2L, 1 }\nstruct R { const long& l; const int& x; }; R r = L;",
    ),
    (
        "designators out of order in a macro",
        "#define L(a, b) { .x = b, .l = a }\nstruct R { const long& l; const int& x; }; R r = L(2L, 1);",
    ),
    (
        "a first member without its braces",
        "struct R { int a[2]; const long& l; }; R r = { 1, 2, 7L };",
    ),
    (
        "designators out of order in a template",
        "struct R { const long& l; const int& x; }; template <int N> R r = { .x = N, .l = 2L }; const void* u = &r<1>;",
    ),
    (
        "a parenthesized list",
        "struct R { int x; const long& l; }; struct S { R r; const int& i; }; S s = { R(1, 2L), 3 };",
    ),
    ("an array", "struct R { int x; const long& l; }; R r[1] = { { 1, 2L } };"),
    // The operands of `?:`, casts and arrays by value beside a temporary.
    (
        "a conditional class member",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; N n = { k ? A{ 1 } : A{ 2 }, 3L };",
    ),
    (
        "a conditional in a class prvalue",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; N n = N{ k ? A{ 1 } : A{ 2 }, 3L };",
    ),
    (
        "a cast conditional in a class prvalue",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; N n = N{ static_cast<A>(k ? A{ 1 } : A{ 2 }), 3L };",
    ),
    (
        "a conditional in an array",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; N na[1] = { N{ k ? A{ 1 } : A{ 2 }, 3L } };",
    ),
    (
        "a conditional in a member's prvalue",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; struct P { N n; int y; }; P p = { N{ k ? A{ 1 } : A{ 2 }, 3L }, 4 };",
    ),
    (
        "a conditional in two prvalues",
        "struct A { const int& r; }; struct N { A a; const long& z; }; int k; N n = N{ A{ k ? A{ 1 } : A{ 2 } }, 3L };",
    ),
    (
        "a base by a prvalue",
        "struct A { const int& r; }; struct B : A { const long& z; }; B b1 = { A{ 1 }, 2L };",
    ),
    (
        "a bound base by a prvalue",
        "struct A { const int& r; }; struct B : A { const long& z; }; const B& b4 = B{ A{ 7 }, 8L };",
    ),
    ("an array of defaults", "struct T { const long& l = 2L; }; T t[2] = { {} };"),
    (
        "an array of nested defaults",
        "struct S { const long& r = 1L; }; struct T { S s; const long& l = 2L; }; T t2[2] = { {} };",
    ),
];

/// Every temporary of a variable whose initializer is not proven answers
/// the Reason, for every compiler.
#[test]
fn an_initializer_that_is_not_proven_is_a_divergence() {
    for (name, src) in NOT_PROVEN {
        let list = "namespace std { template <class E> struct initializer_list { const E* b; decltype(sizeof 0) n; }; }\n";
        refused(name, &format!("{list}{src}"));
    }
}

/// Designators out of the order of the members: clang numbers the
/// temporaries as they are written, kiln as the members are declared. The
/// names are the same; what they name is not.
#[test]
fn designators_out_of_order_number_the_temporaries_apart() {
    let src = "
struct R { const long& l; const int& x; }; R r = { .x = 1, .l = 2L };
";
    let sizes = |want: [(&str, u64); 2]| BTreeMap::from(want.map(|(n, s)| (n.to_owned(), s)));
    assert_eq!(
        temporaries_of(src, Compiler::clang(22)),
        [(8, Err(Reason::KnownDivergence)), (4, Err(Reason::KnownDivergence))]
    );
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let mut symbols = sized_nm(r, "designators out of order", src).unwrap();
        symbols.retain(|n, _| n.starts_with("_ZGR"));
        assert_eq!(symbols, sizes([("_ZGR1r_", 4), ("_ZGR1r0_", 8)]), "{}", r.command);
    }
}

/// A construction virtual table whose base's name mentions the class: clang
/// 19 writes the class out there, the others and kiln abbreviate it.
#[test]
fn a_construction_table_of_a_base_that_mentions_the_class() {
    let src = "
struct V { virtual void f(); int v; }; void V::f() {}
template <class T> struct M : virtual V { void f() override {} virtual void m(); int x; }; template <class T> void M<T>::m() {}
struct D : M<D> { virtual void d(); }; void D::d() {}
template <class T> struct W { struct In : virtual V { virtual void w(); }; }; template <class T> void W<T>::In::w() {}
struct F : W<F>::In { virtual void g(); }; void F::g() {}
namespace n { struct E : M<E*> { virtual void e(); }; void E::e() {} struct B : virtual V { virtual void b(); }; void B::b() {} }
struct H : n::B { virtual void h(); }; void H::h() {}
struct G : M<int> { virtual void g(); }; void G::g() {}
";
    let table = |r: &Role| matches!(r, Role::ConstructionVtable { base_path: Some(_) });
    // What clang 19 writes, what the others write.
    let names = [
        ("_ZTC1D0_1MI1DE", "_ZTC1D0_1MIS_E"),
        ("_ZTC1F0_N1WI1FE2InE", "_ZTC1F0_N1WIS_E2InE"),
        ("_ZTCN1n1EE0_1MIPNS_1EEE", "_ZTCN1n1EE0_1MIPS0_E"),
        ("_ZTC1H0_N1n1BE", "_ZTC1H0_N1n1BE"),
        ("_ZTC1G0_1MIiE", "_ZTC1G0_1MIiE"),
    ];
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let got: Vec<_> = rows_of(src, compiler, table).into_iter().map(|(_, n)| n).collect();
        let want = names.map(|(old, new)| {
            if v == 19 && old != new { Err(Reason::KnownDivergence) } else { Ok(new.to_owned()) }
        });
        assert_eq!(got, want, "{compiler:?}");
    }
    let (real, _) = compilers();
    for r in &real {
        let symbols = nm(r, "construction tables of the class", src);
        for (old, new) in names {
            let (has, lacks) =
                if r.compiler == Compiler::clang(19) { (old, new) } else { (new, old) };
            assert!(symbols.contains(has), "{}: {has} not in {symbols:?}", r.command);
            assert!(old == new || !symbols.contains(lacks), "{}: {lacks}", r.command);
        }
    }
}

/// A program with extended temporaries whose initializer is not proven, and
/// what the compilers make of them.
struct Extended {
    name: &'static str,
    src: &'static str,
    /// The `_ZGR` names clang writes, at 19 and at 22.
    clang: [&'static [&'static str]; 2],
    /// The names g++ writes.
    gnu: &'static [&'static str],
}

const EXTENDED: &[Extended] = &[
    Extended {
        name: "conditional in a list",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; const Q& q = { k ? A{1} : A{2}, 3L };
",
        clang: [&["_ZGR1q0_", "_ZGR1q1_", "_ZGR1q2_", "_ZGR1q3_", "_ZGR1q_"], &["_ZGR1q0_", "_ZGR1q1_", "_ZGR1q2_", "_ZGR1q3_", "_ZGR1q_"]],
        gnu: &["_ZGR1q0_", "_ZGR1q1_", "_ZGR1q_"],
    },
    Extended {
        name: "conditional bound",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; const A& b = k ? A{1} : A{2};
",
        clang: [&["_ZGR1b0_", "_ZGR1b1_", "_ZGR1b_"], &["_ZGR1b0_", "_ZGR1b1_", "_ZGR1b_"]],
        gnu: &["_ZGR1b_"],
    },
    Extended {
        name: "conditional by value",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; A e = k ? A{7} : A{8};
",
        clang: [&["_ZGR1e0_", "_ZGR1e_"], &["_ZGR1e0_", "_ZGR1e_"]],
        gnu: &[],
    },
    Extended {
        name: "conditional in a static local",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; int f() { static const A& s = k ? A{1} : A{2}; return s.r; }
",
        clang: [&["_ZGRZ1fvE1s0_", "_ZGRZ1fvE1s1_", "_ZGRZ1fvE1s_"], &["_ZGRZ1fvE1s0_", "_ZGRZ1fvE1s1_", "_ZGRZ1fvE1s_"]],
        gnu: &["_ZGRZ1fvE1s_"],
    },
    Extended {
        name: "conditional without its middle operand",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; struct B { const int& r; explicit operator bool() const; }; const B& b = B{1} ?: B{2};
",
        clang: [&["_ZGR1b0_", "_ZGR1b_"], &["_ZGR1b0_", "_ZGR1b_"]],
        gnu: &["_ZGR1b_"],
    },
    Extended {
        name: "conditional in a default member initializer",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; struct I { const A& a = k ? A{1} : A{2}; }; I i{};
",
        clang: [&[], &["_ZGR1i0_", "_ZGR1i1_", "_ZGR1i_"]],
        gnu: &["_ZGR1i_"],
    },
    Extended {
        name: "conditional prvalue below the temporary",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; const int& i = k ? 1 : 2; N n = { { k ? 1 : 2 }, 3L };
",
        clang: [&["_ZGR1i_", "_ZGR1n0_", "_ZGR1n_"], &["_ZGR1i_", "_ZGR1n0_", "_ZGR1n_"]],
        gnu: &["_ZGR1i_", "_ZGR1n0_", "_ZGR1n_"],
    },
    Extended {
        name: "parenthesized aggregate",
        src: "
struct F { int a; const int& z; }; F f2(1, 96); int g() { static F f3(2, 97); return f3.a; } F h = F(3, 98);
",
        clang: [&[], &[]],
        gnu: &[],
    },
    Extended {
        name: "reference to a parenthesized aggregate",
        src: "
struct F { int a; const int& z; }; const F& h = F(3, 98);
",
        clang: [&["_ZGR1h_"], &["_ZGR1h_"]],
        gnu: &["_ZGR1h_"],
    },
    Extended {
        name: "parenthesized aggregate in a list",
        src: "
struct F { int a; const int& z; };
struct Z { F f; const long& l; }; Z z{ F(3, 98), 5L };
struct Y { const long& l; F f; }; Y y{ 5L, F(3, 98) };
",
        clang: [&["_ZGR1y_", "_ZGR1z_"], &["_ZGR1y_", "_ZGR1z_"]],
        gnu: &["_ZGR1y_", "_ZGR1z_"],
    },
    Extended {
        name: "parenthesized array",
        src: "
struct A { const int& r; }; A t[2]({1}, {2});
",
        clang: [&["_ZGR1t0_", "_ZGR1t_"], &["_ZGR1t0_", "_ZGR1t_"]],
        gnu: &[],
    },
    Extended {
        name: "prvalue by value",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; N n = { A{1}, 3L }; A m{A{1}}; A t[] = { {1}, A{2} };
",
        clang: [&["_ZGR1n_", "_ZGR1t_"], &["_ZGR1n_", "_ZGR1t_"]],
        gnu: &["_ZGR1m_", "_ZGR1n0_", "_ZGR1n_", "_ZGR1t0_", "_ZGR1t_"],
    },
    Extended {
        name: "comma operand",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; const A& e = (k++, A{1}); N n = { (k++, A{1}), 3L };
",
        clang: [&["_ZGR1e0_", "_ZGR1e_", "_ZGR1n_"], &["_ZGR1e0_", "_ZGR1e_", "_ZGR1n_"]],
        gnu: &["_ZGR1e_", "_ZGR1n_"],
    },
    Extended {
        name: "lvalue of a temporary",
        src: "
struct A { const int& r; };
struct Q { const A& a; const long& z; };
struct N { A a; const long& z; }; int k; Q q = { *&static_cast<const A&>(A{1}), 3L };
",
        clang: [&["_ZGR1q_"], &["_ZGR1q_"]],
        gnu: &["_ZGR1q0_", "_ZGR1q1_", "_ZGR1q_"],
    },
];

#[test]
fn a_temporary_that_is_not_extended_alike_is_a_divergence() {
    let set = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<BTreeSet<_>>();
    for e in EXTENDED {
        refused(e.name, e.src);
    }
    let (real, _) = compilers();
    for (r, e) in real.iter().flat_map(|r| EXTENDED.iter().map(move |e| (r, e))) {
        let want = match (r.compiler.family, r.compiler.version) {
            (Family::Clang, 19) => e.clang[0],
            (Family::Clang, _) => e.clang[1],
            _ => e.gnu,
        };
        let mut symbols = nm(r, e.name, e.src);
        symbols.retain(|n| n.starts_with("_ZGR"));
        assert_eq!(symbols, set(want), "{} by {}", e.name, r.command);
    }
}

/// A covariant result that has the overridden function's class as a base
/// twice: clang and kiln adjust to the first, g++ to the one of the slot.
#[test]
fn a_thunk_to_an_ambiguous_base_is_a_divergence() {
    let bases = "
struct A { virtual A* c(); int a; }; struct L : A { L* c() override; int l; }; struct R : A { R* c() override; int r; };
";
    let programs = [
        ("struct D : L, R { D* c() override; }; D* D::c() { return 0; }", Some("_ZThn16_N1D1cEv")),
        ("struct D : L, R { D* c() override = 0; }; D* D::c() { return 0; }", None),
    ];
    let thunk = |r: &Role| matches!(r, Role::Thunk { .. });
    let (real, _) = compilers();
    for (program, clang) in programs {
        let src = format!("{bases}{program}\n");
        for v in [13, 14, 16, 19, 22] {
            let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
            let last = rows_of(&src, compiler, thunk).pop().map(|(_, n)| n);
            let want = match (v > 16, clang) {
                (true, Some(n)) => Ok(n.to_owned()),
                (true, None) => Err(Reason::NoSymbol),
                (false, _) => Err(Reason::KnownDivergence),
            };
            assert_eq!(last, Some(want), "{compiler:?}: {program}");
        }
        for r in &real {
            let mut symbols = nm(r, "ambiguous result", &src);
            symbols.retain(|n| n.starts_with("_ZTh") || n.starts_with("_ZTc"));
            let gnu = r.compiler.family == Family::Gnu;
            assert_eq!(symbols.contains("_ZTch0_h16_N1D1cEv"), gnu, "{}: {symbols:?}", r.command);
            let first = symbols.contains("_ZThn16_N1D1cEv");
            assert_eq!(first, !gnu && clang.is_some(), "{}: {symbols:?}", r.command);
        }
    }
}

/// The same with the class at one offset of two bases, of which one is
/// virtual: only the virtual base tells the two apart.
#[test]
fn a_thunk_to_a_base_ambiguous_by_its_virtual_base_is_a_divergence() {
    let src = "
struct A { virtual A* c(); int a; }; struct L : A { L* c() override; int l; }; struct R : A { R* c() override; int r; };
struct D : L, virtual R { D* c() override; }; D* D::c() { return 0; }
";
    let clang = ["_ZTv0_n24_N1D1cEv", "_ZTcv0_n24_v0_n24_N1D1cEv"];
    let gnu = ["_ZTch0_v0_n24_N1D1cEv", "_ZTcv0_n24_v0_n24_N1D1cEv"];
    for v in [13, 14, 16] {
        let rows = rows_of(src, Compiler::gnu(v), |r| matches!(r, Role::Thunk { .. }));
        assert!(rows.iter().any(|(_, n)| *n == Err(Reason::KnownDivergence)), "g++ {v}: {rows:?}");
        for n in clang {
            assert!(!rows.iter().any(|(_, r)| r.as_deref() == Ok(n)), "g++ {v}: {rows:?}");
        }
    }
    for r in &compilers().0 {
        let mut symbols = nm(r, "ambiguous virtual base", src);
        symbols.retain(|n| n.starts_with("_ZTv") || n.starts_with("_ZTh") || n.starts_with("_ZTc"));
        let want = if r.compiler.family == Family::Gnu { gnu } else { clang };
        assert_eq!(symbols, want.map(str::to_owned).into(), "{}", r.command);
    }
}

/// The thunks no name is given for: `vectorcall` decorates it, and a label
/// hides whether g++ mangles the function as kiln does.
#[test]
fn a_thunk_of_a_decorated_or_labelled_function_is_a_reason() {
    let thunk = |r: &Role| matches!(r, Role::Thunk { slot: Some(_) });
    let vectorcall = "
struct A { virtual __attribute__((vectorcall)) void f(); int a; };
struct B { virtual __attribute__((vectorcall)) void f(); int b; };
struct C : A, B { __attribute__((vectorcall)) void f() override; }; void C::f() {}
";
    let label = "
struct A { virtual void f(); int a; }; struct B { virtual void f(); int b; };
struct C : A, B { void f() override asm(\"zz\"); }; void C::f() {}
";
    let slot = Role::Thunk { slot: Some(0) };
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let decorated = vec![(slot.clone(), Err(Reason::NotComputed))];
        assert_eq!(rows_of(vectorcall, compiler, thunk), decorated, "{compiler:?}");
        let name = if v > 16 { Ok("_ZThn16_N1C1fEv".to_owned()) } else { Err(Reason::NotModelled) };
        assert_eq!(rows_of(label, compiler, thunk), [(slot.clone(), name)], "{compiler:?}");
    }
}

/// A static anonymous union before a static local counts for the compilers
/// (`_ZGRZ1fvE1a_0_`): the temporary has no name of its own.
#[test]
fn the_temporary_of_a_counted_static_local_is_a_reason() {
    let src = "
inline int f() { { static union { int a; float b; }; a++; } { static const int& a = 1; return a; } }
int u() { return f(); }
";
    let temporary = |r: &Role| matches!(r, Role::ReferenceTemporary { .. });
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let rows = rows_of(src, compiler, temporary);
        assert!(matches!(&rows[..], [(_, Err(_))]), "{compiler:?}: {rows:?}");
    }
    let (real, _) = compilers();
    for r in &real {
        let symbols = nm(r, "counted temporary", src);
        assert!(!symbols.contains("_ZGRZ1fvE1a_"), "{}: {symbols:?}", r.command);
    }
}

/// The types that have a descriptor because another type's refers to it, or
/// because an exception specification names them.
#[test]
fn a_type_has_a_descriptor_for_another() {
    let info =
        "namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }";
    let descriptors = |src: &str, std: Std, compiler: Compiler| -> BTreeSet<String> {
        let opts =
            ParseOptions { clang_compat: level_of(compiler), std, ..ParseOptions::default() };
        let tu = parse_as(src, &opts).unwrap_or_else(|e| panic!("{e:?} in {src}"));
        ok_names(&unit_symbols(&tu.ast, compiler))
            .into_iter()
            .filter(|n| n.starts_with("_ZTI") && !n.contains("type_info") && !n.contains("va_list"))
            .collect()
    };
    let set = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<BTreeSet<_>>();
    let written: &[(String, &[&str])] = &[
        (
            format!("{info} const std::type_info* p = &typeid(void (*)() noexcept);"),
            // `_ZTIFvvE` is written too and has no row.
            &["_ZTIPDoFvvE"],
        ),
        (
            format!("{info} struct Inc; const std::type_info* p = &typeid(int Inc::*);"),
            &["_ZTI3Inc", "_ZTIM3Inci", "_ZTIi"],
        ),
    ];
    let (real, _) = compilers();
    for (src, names) in written {
        for v in [13, 14, 16, 19, 22] {
            let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
            // No test proves g++'s descriptors of functions and members.
            let got = descriptors(src, Std::Cxx26, compiler);
            assert!(got.is_subset(&set(names)), "{compiler:?}: {got:?}");
            assert!(v < 19 || got == set(names), "{compiler:?}: {got:?}");
        }
        for r in &real {
            let mut symbols = nm(r, "descriptors for others", src);
            symbols.retain(|n| n.starts_with("_ZTI") && !n.contains("type_info"));
            assert!(symbols.is_superset(&set(names)), "{}: {symbols:?}", r.command);
            assert!(!symbols.contains("_ZTIDoFvvE"), "{}: {symbols:?}", r.command);
        }
    }
    let thrown = "struct S {}; void f() throw(int*, S*, long) {}";
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let names = ["_ZTI1S", "_ZTIP1S", "_ZTIPi", "_ZTIi", "_ZTIl"];
        assert_eq!(descriptors(thrown, Std::Cxx14, compiler), set(&names), "{compiler:?}");
    }
}

/// No class of a unit with modules is answered for g++.
#[test]
fn a_class_of_a_module_unit_is_not_modelled_for_gnu() {
    let src = "module;
struct X { virtual void f(); }; void X::f() {}
export module m;
";
    let table = |r: &Role| *r == Role::Vtable;
    let answer = |c| rows_of(src, c, table).into_iter().map(|(_, n)| n).collect::<Vec<_>>();
    assert_eq!(answer(Compiler::clang(22)), [Ok("_ZTV1X".to_owned())]);
    for v in [13, 14, 16] {
        assert_eq!(answer(Compiler::gnu(v)), [Err(Reason::NotModelled)], "{v}");
    }
}

/// An automatic reference has its temporary on the stack.
#[test]
fn an_automatic_temporary_has_no_symbol() {
    let src = "int f() { const int& r = 3; static const int& s = 4; return r + s; }";
    let temporary = |r: &Role| matches!(r, Role::ReferenceTemporary { .. });
    let role = Role::ReferenceTemporary { index: 0 };
    for compiler in [Compiler::clang(19), Compiler::clang(22), Compiler::gnu(13)] {
        assert_eq!(
            rows_of(src, compiler, temporary),
            [(role.clone(), Err(Reason::NoSymbol)), (role.clone(), Ok("_ZGRZ1fvE1s_".to_owned()))]
        );
    }
}

/// Where g++ is not proven to agree, the names of a class are a reason: a
/// class of an unnamed namespace, one with abi tags, a parameter object
/// with a member that is no integer, or that g++ 13 leaves out.
#[test]
fn what_no_test_proves_is_not_modelled_for_gnu() {
    let src = "
namespace { struct U { virtual int f(); }; } struct __attribute__((abi_tag(\"t\"))) T { virtual int f(); };
struct F { float f; }; template <F v> const F* a() { return &v; } const F* p = a<F{1.5f}>();
struct E {}; struct N { [[no_unique_address]] E e; int i; }; template <N v> const N* b() { return &v; } const N* q = b<N{{}, 3}>();
union W { int a; }; template <W v> const W* c() { return &v; } const W* r = c<W{1}>();
struct B { int b; }; struct D : B { int d; }; template <D v> const D* e() { return &v; } const D* s = e<D{{1}, 2}>();
";
    let new = |r: &Role| matches!(r, Role::Vtable | Role::TemplateParameterObject);
    let reasons = |c| rows_of(src, c, new).into_iter().map(|(_, n)| n.err()).collect::<Vec<_>>();
    assert_eq!(reasons(Compiler::clang(22)), [None; 6]);
    for v in [13, 14, 16] {
        assert_eq!(reasons(Compiler::gnu(v)), [Some(Reason::NotModelled); 6], "{v}");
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
    for (of, guard) in [("w", "_ZGV1w"), ("s", "_ZGV1s")] {
        let want = |n| [(Role::Declaration, Ok(of)), (Role::Guard, n)];
        assert_rows(src, of, Family::Gnu, &want(Err(Reason::NotModelled)));
        assert_rows(src, of, Family::Clang, &want(Ok(guard)));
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
            for n in declared_names(&tu.ast, &rows).difference(&symbols) {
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
