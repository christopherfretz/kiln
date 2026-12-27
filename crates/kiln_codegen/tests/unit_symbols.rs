//! The unit symbols (spec/abi.md "Unit symbols", WP-6773):
//! `kiln_abi::unit_symbols` names what the compilers name.
//!
//! The differential half compiles each program of [`CASES`] with
//! `clang++-19`, `clang++-22` and `g++` 13, 14 and 16, at `-O0`, reads the
//! object with `nm` and compares both ways: every `Ok` name is a symbol of
//! the object, byte for byte, and every symbol of a computed role is an
//! `Ok` name, but for those a case lists. A compiler that is missing is
//! counted and reported; `KILN_REQUIRE_LLVM=1` makes a missing `clang++`
//! a failure, `KILN_REQUIRE_GNU="13 14 16"` each missing `g++` it lists.
//! `KILN_GCC` names one more `g++`.
//!
//! `KILN_UNIT_SYMBOLS_DUMP=1` prints the rows of every case.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_abi::unit_symbols::{
    AbiFlags, Compiler, Family, Reason, Role, Subject, SymbolName, UnitSymbol, is_the_units_own,
    unit_symbols,
};
use kiln_abi::{Arch, Target};
use kiln_ast::Ast;
use kiln_ast::decl::DeclFlags;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

mod unit_symbols_gnu;
mod unit_symbols_pairing;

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

/// A program that names members of dependent types in the expressions of its
/// signatures, after what every such program declares: `n::m` is left open.
macro_rules! scoped {
    ($src:literal) => {
        concat!(
            "
namespace std {
template <class T> struct is_integral { static constexpr bool value = true; };
template <class T, class U> struct is_same { static constexpr bool value = true; };
template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
}
template <class T> struct Global { static constexpr bool value = true; using type = T; };
template <int N> struct Int {};
namespace other { template <class T> struct Trait { static constexpr bool value = true; }; }
namespace n {
struct H { unsigned long v; };
template <class T> struct Outer { static constexpr bool value = true; using type = Global<T>; };
template <class T, class U = void> struct Default { static constexpr bool value = true; };
template <class T, class U = Outer<T>> struct Chain { static constexpr bool value = true; };
inline namespace v1 { template <class T> struct Inline { static constexpr bool value = true; }; }
template <class T> using Same = Outer<T>;
template <class T> using Member = typename Outer<T>::type;
namespace m {
template <class T> struct Trait {
  static constexpr bool value = true; static constexpr int n = 3; using type = T;
  struct Nest { static constexpr bool value = true; using type = T; };
  template <class U> struct In { static constexpr bool value = true; using type = U; };
  static constexpr bool f(int = 0) { return true; }
  template <class U> static constexpr bool g() { return true; }
};
",
            $src
        )
    };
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
            "_ZGVZZ2iniENKUliE_clEiE1x",
            "_ZZ2iniENKUliE_clEi",
            "_ZZ3genIiEiT_ENKUliE_clEi",
            "_ZZZ2iniENKUliE_clEiE1x",
        ],
    },
    Case {
        name: "scoped names in expressions",
        src: scoped!(
            "
template <class T> std::enable_if_t<Trait<T>::value, H> ret_same(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Outer<T>::value, H> ret_enclosing(T*, T*) { return {1}; }
template <class T> std::enable_if_t<other::Trait<T>::value, H> ret_unrelated(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Global<T>::value, H> ret_global(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::is_integral<T>::value, H> ret_std(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Inline<T>::value, H> ret_inline(T*, T*) { return {1}; }
template <class T> typename std::enable_if<Trait<T>::value, H>::type ret_member(T*, T*) { return {1}; }
template <class T> std::enable_if_t<n::m::Trait<T>::value, H> ret_qualified(T*, T*) { return {1}; }
template <class T> std::enable_if_t<::n::m::Trait<T>::value, H> ret_from_global(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value> ret_void(T*, T*) {  }
template <class T> std::enable_if_t<Default<T>::value, H> ret_default(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Chain<T>::value, H> ret_chain(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Default<T, H>::value, H> ret_two_args(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<const T&>::value, const H*> ret_const(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<typename Trait<T>::type>::value, H> ret_argument(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Outer<T>::type::value, H> ret_member_type(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Same<T>::value, H> ret_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Member<T>::value, H> ret_member_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<T::value, typename T::type*> ret_parameter(T*, T*) { return 0; }
template <class T> std::enable_if_t<T::type::value, H> ret_parameter_type(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::template In<T>::value, H> nest_template(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::Nest::value, H> nest_class(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::Nest::value && Trait<T>::Nest::value, H> nest_twice(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::template In<T>::value, typename Trait<T>::template In<T>*> nest_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::template In<T>::value, typename Trait<T>::template In<T>::type> nest_type_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<!Trait<T>::value == false, H> op_not(T*, T*) { return {1}; }
template <class T> std::enable_if_t<!(Trait<T>::value && !Outer<T>::value) || 1 + Trait<T>::n == 4, H> op_mixed(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::f(), H> op_call(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value && Trait<T>::value, H> op_same(T*, T*) { return {1}; }
template <class T, class U> std::enable_if_t<std::is_same<T, U>::value && Outer<T>::value, Outer<T>*> two(T*, U*, Outer<U>*) { return 0; }
template <class T> H par_same(T*, typename std::enable_if<Trait<T>::value, int*>::type) { return {1}; }
template <class T> H par_enclosing(T*, std::enable_if_t<Outer<T>::value, int*>) { return {1}; }
template <class T> H par_std(T*, std::enable_if_t<std::is_integral<T>::value, int*>) { return {1}; }
template <class T> H par_two(std::enable_if_t<Trait<T>::value, T*>, std::enable_if_t<Trait<T>::value, int*>, std::enable_if_t<Outer<T>::value, int*>, T) { return {1}; }
template <class T> H arg_same(T*, Int<Trait<T>::n>*) { return {1}; }
template <class T> H arg_sum(T*, Int<Trait<T>::n + 1>*, Int<Trait<T>::n>*) { return {1}; }
template <class T> H arg_nested(T*, std::enable_if<Trait<T>::value, std::enable_if<Outer<T>::value, T>>*) { return {1}; }
template <class T> auto dec_value(T*, T*) -> decltype(Trait<T>::value) { return true; }
template <class T> auto dec_call(T*, T*) -> decltype(Trait<T>::f()) { return true; }
struct S {
  template <class T> S(T*, std::enable_if_t<Trait<T>::value, int*>) {}
  template <class T> std::enable_if_t<Trait<T>::value, S&> operator+=(T*) { return *this; }
  template <class T> std::enable_if_t<Trait<T>::value, int> get(T*) const { return 1; }
};
template <class T> std::enable_if_t<Trait<T>::value, int> local(T*, int k) { static int x = k; return x; }
} }
template <class T> std::enable_if_t<Global<T>::value, n::H> from_global(T*, T*) { return {1}; }
template <class T> std::enable_if_t<n::m::Trait<T>::value, n::H> from_global_in(T*, T*) { return {1}; }
void use(unsigned long* p, int* q, Global<int>* g, n::Outer<int>* o) {
  using namespace n; using namespace n::m;
  ret_same(p, p); ret_enclosing(p, p); ret_unrelated(p, p); ret_global(p, p); ret_std(p, p);
  ret_inline(p, p); ret_member(p, p); ret_qualified(p, p); ret_from_global(p, p);
  ret_void(p, p); ret_default(p, p); ret_chain(p, p); ret_two_args(p, p); ret_const(p, p);
  ret_argument(p, p); ret_member_type(p, p); ret_alias(p, p); ret_member_alias(p, p); nest_template(p, p);
  nest_class(p, p); nest_twice(p, p); nest_type(p, p); nest_type_type(p, p); op_not(p, p);
  op_mixed(p, p); op_call(p, p); op_same(p, p); dec_value(p, p); dec_call(p, p);
  from_global(p, p); from_global_in(p, p);
  ret_parameter(g, g); ret_parameter_type(o, o); two(p, q, (Outer<int>*)0); par_same(p, q); par_enclosing(p, q); par_std(p, q);
  par_two<unsigned long>(p, q, q, 1); arg_same(p, (Int<3>*)0); arg_sum(p, (Int<4>*)0, (Int<3>*)0);
  arg_nested(p, (std::enable_if<true, std::enable_if<true, unsigned long>>*)0); S s(p, q); s += p; s.get(p); local(p, 1);
}
"
        ),
        idle: &[
            "_ZN1n1m1SC1ImEEPT_NSt9enable_ifIXsr5TraitIS3_EE5valueEPiE4typeE",
            "_ZN1n1m5TraitIRKmE1fEi",
            "_ZN1n1m5TraitIRKmE1nE",
            "_ZN1n1m5TraitIRKmE5valueE",
            "_ZN1n1m5TraitImE1fEi",
            "_ZN1n1m5TraitImE1nE",
            "_ZN1n1m5TraitImE2InImE5valueE",
            "_ZN1n1m5TraitImE4Nest5valueE",
            "_ZN1n1m5TraitImE5valueE",
            "_ZN1n2v16InlineImE5valueE",
            "_ZN1n5ChainImNS_5OuterImEEE5valueE",
            "_ZN1n5OuterIiE5valueE",
            "_ZN1n5OuterImE5valueE",
            "_ZN1n7DefaultImNS_1HEE5valueE",
            "_ZN1n7DefaultImvE5valueE",
            "_ZN5other5TraitImE5valueE",
            "_ZN6GlobalIiE5valueE",
            "_ZN6GlobalImE5valueE",
            "_ZNSt11is_integralImE5valueE",
            "_ZNSt7is_sameImiE5valueE",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "scoped names beside literals, aliases and member templates",
        src: scoped!(
            "
} }
namespace n {
template <class T> concept Any = true;
template <Any T> struct Con { static constexpr bool value = true; };
template <class T> struct __attribute__((abi_tag(\"x\"))) Tag { static constexpr bool value = true; };
template <class T> struct Two { template <class U, class V> struct In { static constexpr bool value = true; }; template <class... U> struct Pk { static constexpr bool value = true; }; using type = Two; static constexpr int one() { return 1; } static constexpr bool value = true; };
template <class T> using Ptr = Outer<T*>; template <class T> using Con2 = const Outer<T>;
template <class T, class U = T> using Def2 = Default<T, U>;
extern \"C++\" { template <class T> struct Ext { static constexpr bool value = true; }; }
enum E { e0 };
namespace m {
template <class T> std::enable_if_t<true && Trait<T>::value, H> lit_and(T*, T*) { return {1}; }
template <class T> std::enable_if_t<1 && Trait<T>::value, H> lit_one(T*, T*) { return {1}; }
template <class T> std::enable_if_t<1 == 1 && Trait<T>::value, H> lit_only_l(T*, T*) { return {1}; }
template <class T> std::enable_if_t<!0 && Trait<T>::value, H> lit_not(T*, T*) { return {1}; }
template <class T> std::enable_if_t<!false && Trait<T>::value, H> lit_not_t(T*, T*) { return {1}; }
template <class T> std::enable_if_t<1 + 2 == Trait<T>::n, H> lit_sum(T*, T*) { return {1}; }
template <class T> std::enable_if_t<(1) == 1 || Trait<T>::value, H> lit_paren(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value == true, H> lit_bool_eq(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value == 1, H> lit_int_eq(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::n + 2147483644 == 2147483647, H> lit_big(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::n == 0x3, H> lit_hex(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Con<T>::value, H> con(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Tag<T>::value, H> tag(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Two<T>::template In<T, T*>::value, H> two_args(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Two<T>::template Pk<T, T>::value, H> mem_pack(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Two<T>::template Pk<>::value, H> mem_pack0(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Ptr<T>::value, H> ptr_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Con2<T>::value, H> const_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Def2<T>::value, H> def_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Ext<T>::value, H> ext(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Default<T, E>::value, E> enum_arg(T*, T*) { return e0; }
template <class T> std::enable_if_t<Trait<T>::value, struct Trait<T>*> struct_kw(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<decltype(Trait<T>::f())>::value, H> dcl_scope(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value, decltype(Trait<T>::f())> dcl_arg(T*, T*) { return true; }
template <class T> std::enable_if_t<Trait<T>::value, decltype(Trait<T>::value)> dcl_arg_v(T*, T*) { return true; }
template <class T> std::enable_if_t<Trait<const T>::value && Trait<volatile T>::value && Trait<T>::value, const T*> const_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T**>::value && Trait<T*>::value, T**> ptrs(T*, T*) { return 0; }
template <class T> std::enable_if_t<Two<T>::type::type::value, H> self_type(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::f() && Trait<T>::f(), H> call_twice(T*, T*) { return {1}; }
template <class T> std::enable_if_t<!!Trait<T>::f(), H> call_not(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Two<T>::one() + 1 == 2, H> one(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T&&>::value, T&&> rref(T*, T*) { return static_cast<T&&>(*new T); }
template <class T> std::enable_if_t<Trait<std::enable_if_t<Trait<T>::value, T>>::value, H> nested_en(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::enable_if_t<Trait<T>::value, Trait<T>>::value, H> nested_en2(T*, T*) { return {1}; }
template <class T> typename std::enable_if<std::is_integral<T>::value && std::is_same<T, T>::value, std::is_integral<T>>::type* member_std(T*, T*) { return 0; }
template <class T> Trait<T>* spec_first(T*, T*) { return 0; }
template <class T> H par_order(Trait<T>*, std::enable_if_t<Trait<T>::value, T*>) { return {1}; }
template <class T> H par_member(typename Trait<T>::type*, std::enable_if_t<Trait<T>::value, T*>, T) { return {1}; }
} }
void use(unsigned long* p) { using namespace n; using namespace n::m;
  lit_and(p, p); lit_one(p, p); lit_only_l(p, p); lit_not(p, p); lit_not_t(p, p); lit_sum(p, p);
  lit_paren(p, p); lit_bool_eq(p, p); lit_int_eq(p, p); lit_big(p, p); lit_hex(p, p); con(p, p);
  tag(p, p); two_args(p, p); mem_pack(p, p); mem_pack0(p, p); ptr_alias(p, p);
  const_alias(p, p); def_alias(p, p); ext(p, p); enum_arg(p, p); struct_kw(p, p);
  dcl_scope(p, p); dcl_arg(p, p); dcl_arg_v(p, p); const_type(p, p); ptrs(p, p);
  self_type(p, p); call_twice(p, p); call_not(p, p); one(p, p); rref(p, p); nested_en(p, p);
  nested_en2(p, p); member_std(p, p); spec_first(p, p); par_order<unsigned long>(0, p);
  par_member<unsigned long>(p, p, 1);
}
"
        ),
        idle: &[
            "_ZN1n1m5TraitIKmE1fEi",
            "_ZN1n1m5TraitIKmE1nE",
            "_ZN1n1m5TraitIKmE5valueE",
            "_ZN1n1m5TraitIOmE1fEi",
            "_ZN1n1m5TraitIOmE1nE",
            "_ZN1n1m5TraitIOmE5valueE",
            "_ZN1n1m5TraitIPPmE1fEi",
            "_ZN1n1m5TraitIPPmE1nE",
            "_ZN1n1m5TraitIPPmE5valueE",
            "_ZN1n1m5TraitIPmE1fEi",
            "_ZN1n1m5TraitIPmE1nE",
            "_ZN1n1m5TraitIPmE5valueE",
            "_ZN1n1m5TraitIVmE1fEi",
            "_ZN1n1m5TraitIVmE1nE",
            "_ZN1n1m5TraitIVmE5valueE",
            "_ZN1n1m5TraitIbE1fEi",
            "_ZN1n1m5TraitIbE1nE",
            "_ZN1n1m5TraitIbE5valueE",
            "_ZN1n1m5TraitImE1fEi",
            "_ZN1n1m5TraitImE1nE",
            "_ZN1n1m5TraitImE5valueE",
            "_ZN1n3ConImE5valueE",
            "_ZN1n3ExtImE5valueE",
            "_ZN1n3TagB1xImE5valueE",
            "_ZN1n3TwoImE2InImPmE5valueE",
            "_ZN1n3TwoImE2PkIJEE5valueE",
            "_ZN1n3TwoImE2PkIJmmEE5valueE",
            "_ZN1n3TwoImE3oneEv",
            "_ZN1n3TwoImE5valueE",
            "_ZN1n5OuterIPmE5valueE",
            "_ZN1n5OuterImE5valueE",
            "_ZN1n7DefaultImNS_1EEE5valueE",
            "_ZN1n7DefaultImmE5valueE",
            "_ZNSt11is_integralImE5valueE",
            "_ZNSt7is_sameImmE5valueE",
        ],
        clang: &[],
        gnu: &[
            "_ZN1n1m10spec_firstImEEPNS0_5TraitIT_EEPS3_S6_",
            "_ZN1n1m3tagImEENSt9enable_ifIXsrNS_3TagB1xIT_EE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m7lit_notImEENSt9enable_ifIXaantLi0EsrNS0_5TraitIT_EE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m9ptr_aliasImEENSt9enable_ifIXsrNS_5OuterIPT_EE5valueENS_1HEE4typeES5_S5_",
        ],
    },
    Case {
        name: "scoped names beside dependent parameter types and std abbreviations",
        src: scoped!(
            "
} }
namespace std {
template <class C> struct char_traits {};
template <class T> struct allocator { static constexpr bool value = true; using type = T; static constexpr bool f() { return true; } template <class U> struct In { static constexpr bool value = true; }; };
template <class C, class T = char_traits<C>, class A = allocator<C>> struct basic_string { static constexpr bool value = true; using type = C; };
template <class C, class T = char_traits<C>> struct basic_istream { static constexpr bool value = true; };
template <class C, class T = char_traits<C>> struct basic_ostream { static constexpr bool value = true; };
template <class C, class T = char_traits<C>> struct basic_iostream { static constexpr bool value = true; };
}
namespace n {
template <class T, T V> struct Val { static constexpr bool value = true; };
template <class T, class U, U V> struct Val2 { static constexpr bool value = true; };
template <class T, int V> struct IntVal { static constexpr bool value = true; };
template <class T, auto V> struct AutoVal { static constexpr bool value = true; };
template <class T, int V> using ValInt = IntVal<T, V>;
namespace m {
template <class T> std::enable_if_t<Val2<T, int, 3>::value, H> lit_known(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val2<T, bool, true>::value, H> lit_known_bool(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val2<T, int, (3)>::value, H> lit_known_paren(T*, T*) { return {1}; }
template <class T> std::enable_if_t<IntVal<T, 3>::value && AutoVal<T, 3>::value, H> lit_nondep(T*, T*) { return {1}; }
template <class T> std::enable_if_t<IntVal<T, 1 + 2>::value, H> lit_nondep_sum(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, 1 + 2>::value, H> dep_sum(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, !false>::value, H> dep_not(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, Trait<T>::n>::value && Val<int, Trait<T>::n>::value, H> dep_scoped(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, 1 + Trait<T>::n>::value, H> dep_scoped_sum(T*, T*) { return {1}; }
template <class T> std::enable_if_t<ValInt<T, 3>::value, H> lit_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::allocator<T*>::value, typename std::allocator<T*>::type> al_pointer(T*, T*) { return 0; }
template <class T> std::enable_if_t<std::allocator<const T>::value, H> al_const(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<std::allocator<T>>::value, std::allocator<T>*> al_argument(T*, T*) { return 0; }
template <class T> std::enable_if_t<std::basic_string<T>::value, H> str_all(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value, typename std::basic_string<T>::type> str_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<Default<T, std::basic_string<char>>::value, std::basic_string<char>*> str_char(T*, T*) { return 0; }
template <class T> std::enable_if_t<Default<T, const std::basic_string<char>>::value, H> str_const(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::basic_istream<T>::value && std::basic_ostream<T>::value && std::basic_iostream<T>::value, H> streams(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Default<T, std::basic_istream<char>>::value && Default<T, std::basic_ostream<char>>::value && Default<T, std::basic_iostream<char>>::value, H> streams_char(T*, T*) { return {1}; }
template <class T> H par_known(T*, Val2<T, int, 3>*, Val2<T, int, 3>*, std::enable_if_t<Trait<T>::value, int*>) { return {1}; }
template <class T, class U> std::enable_if_t<std::allocator<U>::value, H> al_second(T*, U*) { return {1}; }
} }
void use(unsigned long* p, int* q) {
  using namespace n; using namespace n::m;
  lit_known(p, p); lit_known_bool(p, p); lit_known_paren(p, p); lit_nondep(p, p);
  lit_nondep_sum(p, p); dep_sum(p, p); dep_not(p, p); dep_scoped(p, p); dep_scoped_sum(p, p);
  lit_alias(p, p); al_pointer(p, p); al_const(p, p); al_argument(p, p); str_all(p, p);
  str_type(p, p); str_char(p, p); str_const(p, p); streams(p, p); streams_char(p, p);
  par_known(p, (Val2<unsigned long, int, 3>*)0, (Val2<unsigned long, int, 3>*)0, q); al_second(p, q);
}
"
        ),
        idle: &[
            "_ZN1n1m5TraitISaImEE1fEi",
            "_ZN1n1m5TraitISaImEE1nE",
            "_ZN1n1m5TraitISaImEE5valueE",
            "_ZN1n1m5TraitImE1fEi",
            "_ZN1n1m5TraitImE1nE",
            "_ZN1n1m5TraitImE5valueE",
            "_ZN1n3ValIiLi3EE5valueE",
            "_ZN1n3ValImLm1EE5valueE",
            "_ZN1n3ValImLm3EE5valueE",
            "_ZN1n3ValImLm4EE5valueE",
            "_ZN1n4Val2ImbLb1EE5valueE",
            "_ZN1n4Val2ImiLi3EE5valueE",
            "_ZN1n6IntValImLi3EE5valueE",
            "_ZN1n7AutoValImLi3EE5valueE",
            "_ZN1n7DefaultImKSsE5valueE",
            "_ZN1n7DefaultImSdE5valueE",
            "_ZN1n7DefaultImSiE5valueE",
            "_ZN1n7DefaultImSoE5valueE",
            "_ZN1n7DefaultImSsE5valueE",
            "_ZNSaIKmE1fEv",
            "_ZNSaIKmE5valueE",
            "_ZNSaIPmE1fEv",
            "_ZNSaIPmE5valueE",
            "_ZNSaIiE1fEv",
            "_ZNSaIiE5valueE",
            "_ZNSbImSt11char_traitsImESaImEE5valueE",
            "_ZNSt13basic_istreamImSt11char_traitsImEE5valueE",
            "_ZNSt13basic_ostreamImSt11char_traitsImEE5valueE",
            "_ZNSt14basic_iostreamImSt11char_traitsImEE5valueE",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "scoped names that keep a reason",
        src: scoped!(
            "
} }
namespace n {
template <class... T> struct Pack { static constexpr bool value = true; };
template <class T, bool B = true> struct Flag { static constexpr bool value = true; };
template <class T, class U> using Unused = typename Outer<T>::type;
template <bool B, class T, class U> using Third = typename std::enable_if<B, T>::type;
struct Class { template <class T> struct In { static constexpr bool value = true; }; };
}
namespace std {
template <class C> struct char_traits {};
template <class T> struct allocator { static constexpr bool value = true; using type = T; static constexpr bool f() { return true; } template <class U> struct In { static constexpr bool value = true; }; };
template <class C, class T = char_traits<C>, class A = allocator<C>> struct basic_string { static constexpr bool value = true; using type = C; };
template <class C, class T = char_traits<C>> struct basic_istream { static constexpr bool value = true; };
template <class C, class T = char_traits<C>> struct basic_ostream { static constexpr bool value = true; };
template <class C, class T = char_traits<C>> struct basic_iostream { static constexpr bool value = true; };
}
namespace n {
template <class T, T V> struct Val { static constexpr bool value = true; };
template <class T, class U, U V> struct Val2 { static constexpr bool value = true; };
template <class T, int V> struct IntVal { static constexpr bool value = true; };
template <class T, auto V> struct AutoVal { static constexpr bool value = true; };
template <class T, typename Outer<T>::type::type V> struct MemVal { static constexpr bool value = true; };
template <class T, class U = Val<T, 3>> struct DefVal { static constexpr bool value = true; };
template <class T, T V> using DepAlias = IntVal<T, V>; template <class T, bool V> using BoolAlias = Val<T, V>;
template <class T> using Alloc = std::allocator<T>;
template <class T, class U = typename std::allocator<T>::type> struct DefAlloc { static constexpr bool value = true; };
struct Ops { struct Nest {}; static constexpr bool value = true; int operator()(); int operator[](int); operator int(); int operator+(); };
template <class T> struct AllocIn { template <class U> static std::enable_if_t<std::allocator<U>::value, H> al_in(U*) { return {1}; } };
struct Calls : Ops {
  template <class T> auto op_call_operator(T*) -> decltype(T::operator()()) { return 0; }
  template <class T> auto op_index(T*) -> decltype(T::operator[](1)) { return 0; }
  template <class T> auto op_convert(T*) -> decltype(T::operator int()) { return 0; }
  template <class T> auto op_plus(T*) -> decltype(T::operator+()) { return 0; }
};
namespace m {
template <class T> std::enable_if_t<Pack<T, T>::value, H> pack(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Flag<T>::value, H> default_value(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Unused<T, H>::value, H> unused_alias(T*, T*) { return {1}; }
template <class T> Third<Outer<T>::value, H, T> unused_in_third(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Class::In<T>::value, H> class_member(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::Nest::value, typename Trait<T>::Nest*> nest_and_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::f(1), H> call_argument(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::template g<T>(), H> call_template(T*, T*) { return {1}; }
template <class T> std::enable_if_t<bool(Trait<T>::value), H> cast(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::n - 2 == 1, H> minus(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::n == 3L, H> literal_long(T*, T*) { return {1}; }
template <class T> typename Trait<T>::type no_scoped_name(T*, T*) { return 1; }
template <class T> H no_scoped_type(T*, Trait<T>*) { return {1}; }
template <class T, std::enable_if_t<Trait<T>::value, int> = 0> H parameter(T*, T*) { return {1}; }
template <class T> std::enable_if_t<sizeof(Trait<T>) == 1, H> size(T*, T*) { return {1}; }
template <class T> auto dec_paren(T*, T*) -> decltype((Trait<T>::value)) { return Trait<T>::value; }
template <class T> auto dec_and(T*, T*) -> decltype(Trait<T>::value && true) { return true; }
template <class T> std::enable_if_t<Val<T, 3>::value, H> lit_dep(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, (3)>::value, H> lit_dep_paren(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val<T, true>::value, H> lit_dep_bool(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<Val<T, 3>>::value, H> lit_dep_arg(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value, Val<T, 3>*> lit_dep_result(T*, T*) { return 0; }
template <class T> std::enable_if_t<MemVal<T, 1>::value, H> lit_member(T*, T*) { return {1}; }
template <class T> std::enable_if_t<DefVal<T>::value, H> lit_default(T*, T*) { return {1}; }
template <class T> std::enable_if_t<DepAlias<T, 3>::value, H> lit_alias_dep(T*, T*) { return {1}; }
template <class T> std::enable_if_t<BoolAlias<T, 1>::value, H> lit_alias_bool(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val2<T, long, 3>::value, H> lit_convert(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Val2<T, int, 1 + 2>::value, H> lit_convert_sum(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::allocator<T>::value, H> al_value(T*, T*) { return {1}; }
template <class T> std::enable_if_t<std::allocator<T>::f(), H> al_call(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::value, typename std::allocator<T>::type> al_type(T*, T*) { return 0; }
template <class T> std::enable_if_t<std::allocator<T>::template In<T>::value, H> al_member(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Alloc<T>::value, H> al_alias(T*, T*) { return {1}; }
template <class T> std::enable_if_t<DefAlloc<T>::value, H> al_default(T*, T*) { return {1}; }
template <class T> std::enable_if_t<Trait<T>::n == 3, Int<-Trait<T>::n>*> un_minus(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::n == 3, Int<~Trait<T>::n>*> un_tilde(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::n == 3, Int<+Trait<T>::n>*> un_plus(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::value, Default<Int<Trait<T>::n>, Int<(Trait<T>::n)>>*> parens(T*, T*) { return 0; }
template <class T> std::enable_if_t<Trait<T>::value, struct Trait<T>::Nest*> kw_member(T*, T*) { return 0; }
template <class T> H al_par(T*, std::enable_if_t<std::allocator<T>::value, int*>) { return {1}; }
template <class T> auto al_dec(T*, T*) -> decltype(std::allocator<T>::value) { return true; }
template <class T> std::enable_if_t<T::value, struct T::Nest*> kw_parameter(T*) { return 0; }
template <class T> H in_function(void (*)(std::enable_if_t<Trait<T>::value, T>), T*) { return {1}; }
template <class T> H in_array(std::enable_if_t<Trait<T>::value, T> (&)[2], T*) { return {1}; }
} }
void use(unsigned long* p) {
  using namespace n; using namespace n::m;
  pack(p, p); default_value(p, p); unused_alias(p, p);
  unused_in_third(p, p); class_member(p, p); nest_and_type(p, p); call_argument(p, p);
  call_template(p, p); cast(p, p); minus(p, p); literal_long(p, p); parameter(p, p); size(p, p);
  dec_paren(p, p); dec_and(p, p);
  no_scoped_name(p, p); no_scoped_type(p, (Trait<unsigned long>*)0);
  lit_dep(p, p); lit_dep_paren(p, p); lit_dep_bool(p, p); lit_dep_arg(p, p);
  lit_dep_result(p, p); lit_member(p, p); lit_default(p, p); lit_alias_dep(p, p);
  lit_alias_bool(p, p); lit_convert(p, p); lit_convert_sum(p, p); al_value(p, p); al_call(p, p);
  al_type(p, p); al_member(p, p); al_alias(p, p); al_default(p, p); un_minus(p, p);
  un_tilde(p, p); un_plus(p, p); parens(p, p); kw_member(p, p); al_dec(p, p);
  al_par(p, (int*)0); AllocIn<int>::al_in(p); Ops o; Calls c; kw_parameter(&o);
  c.op_call_operator(&o); c.op_index(&o); c.op_convert(&o); c.op_plus(&o);
  unsigned long a[2]; in_function(0, p); in_array(a, p);
}
"
        ),
        idle: &[
            "_ZN1n1m5TraitINS_3ValImLm3EEEE1fEi",
            "_ZN1n1m5TraitINS_3ValImLm3EEEE1nE",
            "_ZN1n1m5TraitINS_3ValImLm3EEEE5valueE",
            "_ZN1n1m5TraitImE1fEi",
            "_ZN1n1m5TraitImE1gImEEbv",
            "_ZN1n1m5TraitImE1nE",
            "_ZN1n1m5TraitImE4Nest5valueE",
            "_ZN1n3Ops5valueE",
            "_ZN1n3OpsclEv",
            "_ZN1n3OpscviEv",
            "_ZN1n3OpsixEi",
            "_ZN1n3OpspsEv",
            "_ZN1n3ValImLm1EE5valueE",
            "_ZN1n3ValImLm3EE5valueE",
            "_ZN1n4FlagImLb1EE5valueE",
            "_ZN1n4PackIJmmEE5valueE",
            "_ZN1n4Val2ImiLi3EE5valueE",
            "_ZN1n4Val2ImlLl3EE5valueE",
            "_ZN1n5Class2InImE5valueE",
            "_ZN1n5OuterImE5valueE",
            "_ZN1n6DefValImNS_3ValImLm3EEEE5valueE",
            "_ZN1n6IntValImLi3EE5valueE",
            "_ZN1n6MemValImLm1EE5valueE",
            "_ZN1n8DefAllocImmE5valueE",
            "_ZN6GlobalImE5valueE",
            "_ZNSaImE1fEv",
            "_ZNSaImE2InImE5valueE",
            "_ZNSaImE5valueE",
        ],
        clang: &[],
        gnu: &[
            "_ZN1n1m10al_defaultImEENSt9enable_ifIXsrNS_8DefAllocIT_NSa4typeEEE5valueENS_1HEE4typeEPS4_SA_",
            "_ZN1n1m10lit_memberImEENSt9enable_ifIXsrNS_6MemValIT_XLi1EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m11in_functionImEENS_1HEPFvNSt9enable_ifIXsrNS0_5TraitIT_EE5valueES5_E4typeEEPS5_",
            "_ZN1n1m11lit_convertImEENSt9enable_ifIXsrNS_4Val2IT_lLl3EEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m11lit_defaultImEENSt9enable_ifIXsrNS_6DefValIT_NS_3ValIS4_XLi3EEEEEE5valueENS_1HEE4typeEPS4_SB_",
            "_ZN1n1m11lit_dep_argImEENSt9enable_ifIXsrNS0_5TraitINS_3ValIT_XLi3EEEEEE5valueENS_1HEE4typeEPS5_SB_",
            "_ZN1n1m12class_memberImEENSt9enable_ifIXsrNS_5Class2InIT_EE5valueENS_1HEE4typeEPS5_SA_",
            "_ZN1n1m12kw_parameterINS_3OpsEEENSt9enable_ifIXsrT_5valueEPNS4_4NestEE4typeEPS4_",
            "_ZN1n1m12lit_dep_boolImEENSt9enable_ifIXsrNS_3ValIT_XLb1EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m12literal_longImEENSt9enable_ifIXeqsrNS0_5TraitIT_EE1nLl3EENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m12unused_aliasImEENSt9enable_ifIXsrNS_5OuterIT_E4typeE5valueENS_1HEE4typeEPS4_SA_",
            "_ZN1n1m13call_templateImEENSt9enable_ifIXclsrNS0_5TraitIT_EE1gIS4_EEENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m13lit_alias_depImEENSt9enable_ifIXsrNS_6IntValIT_XLi3EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m13lit_dep_parenImEENSt9enable_ifIXsrNS_3ValIT_XLi3EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m13nest_and_typeImEENSt9enable_ifIXsrNS0_5TraitIT_E4NestE5valueEPS6_E4typeEPS4_SA_",
            "_ZN1n1m14lit_alias_boolImEENSt9enable_ifIXsrNS_3ValIT_XLb1EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m14lit_dep_resultImEENSt9enable_ifIXsrNS0_5TraitIT_EE5valueEPNS_3ValIS4_XLi3EEEEE4typeEPS4_SB_",
            "_ZN1n1m14no_scoped_nameImEENS0_5TraitIT_E4typeEPS3_S6_",
            "_ZN1n1m14no_scoped_typeImEENS_1HEPT_PNS0_5TraitIS3_EE",
            "_ZN1n1m15lit_convert_sumImEENSt9enable_ifIXsrNS_4Val2IT_iLi3EEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m15unused_in_thirdImEENSt9enable_ifIXsrNS_5OuterIT_EE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m4castImEENSt9enable_ifIXcvbsrNS0_5TraitIT_EE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m4sizeImEENSt9enable_ifIXeqstNS0_5TraitIT_EELi1EENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m5minusImEENSt9enable_ifIXeqmisrNS0_5TraitIT_EE1nLi2ELi1EENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m6al_decImEEDtsrSaIT_E5valueEPS2_S5_",
            "_ZN1n1m6al_parImEENS_1HEPT_NSt9enable_ifIXsrSaIS3_E5valueEPiE4typeE",
            "_ZN1n1m6parensImEENSt9enable_ifIXsrNS0_5TraitIT_EE5valueEPNS_7DefaultI3IntIXsrS5_1nEES8_EEE4typeEPS4_SD_",
            "_ZN1n1m7al_callImEENSt9enable_ifIXclsrSa1fEENS_1HEE4typeEPT_S7_",
            "_ZN1n1m7al_typeImEENSt9enable_ifIXsrNS0_5TraitIT_EE5valueENSa4typeEE4typeEPS4_S9_",
            "_ZN1n1m7dec_andImEEDTaasrNS0_5TraitIT_EE5valueLb1EEPS3_S6_",
            "_ZN1n1m7lit_depImEENSt9enable_ifIXsrNS_3ValIT_XLi3EEEE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m7un_plusImEENSt9enable_ifIXeqsrNS0_5TraitIT_EE1nLi3EEP3IntIXpssrS5_1nEEE4typeEPS4_SB_",
            "_ZN1n1m8al_aliasImEENSt9enable_ifIXsrSa5valueENS_1HEE4typeEPT_S7_",
            "_ZN1n1m8al_valueImEENSt9enable_ifIXsrSa5valueENS_1HEE4typeEPT_S7_",
            "_ZN1n1m8in_arrayImEENS_1HERA2_NSt9enable_ifIXsrNS0_5TraitIT_EE5valueES5_E4typeEPS5_",
            "_ZN1n1m8un_minusImEENSt9enable_ifIXeqsrNS0_5TraitIT_EE1nLi3EEP3IntIXngsrS5_1nEEE4typeEPS4_SB_",
            "_ZN1n1m8un_tildeImEENSt9enable_ifIXeqsrNS0_5TraitIT_EE1nLi3EEP3IntIXcosrS5_1nEEE4typeEPS4_SB_",
            "_ZN1n1m9al_memberImEENSt9enable_ifIXsrNSa2InIT_EE5valueENS_1HEE4typeEPS4_S9_",
            "_ZN1n1m9dec_parenImEEDTsrNS0_5TraitIT_EE5valueEPS3_S6_",
            "_ZN1n1m9kw_memberImEENSt9enable_ifIXsrNS0_5TraitIT_EE5valueEPNS5_4NestEE4typeEPS4_SA_",
            "_ZN1n1m9parameterImLi0EEENS_1HEPT_S4_",
            "_ZN1n5Calls10op_convertINS_3OpsEEEDTclsrT_oncviEEPS3_",
            "_ZN1n5Calls16op_call_operatorINS_3OpsEEEDTclsrT_onclEEPS3_",
            "_ZN1n5Calls7op_plusINS_3OpsEEEDTclsrT_onplEEPS3_",
            "_ZN1n5Calls8op_indexINS_3OpsEEEDTclsrT_onixLi1EEEPS3_",
            "_ZN1n7AllocInIiE5al_inImEENSt9enable_ifIXsrSa5valueENS_1HEE4typeEPT_",
        ],
    },
    Case {
        name: "std allocator declared in a linkage specification",
        src: "
template <bool B> struct enable_if {}; template <> struct enable_if<true> { using type = int; };
extern \"C++\" { namespace std { template <class T> struct allocator { static constexpr bool value = true; }; } }
template <class T> typename enable_if<std::allocator<T>::value>::type around(T) { return 0; }
void use() { around(1); }
",
        idle: &["_ZNSaIiE5valueE"],
        clang: &[],
        gnu: &["_Z6aroundIiEN9enable_ifIXsrSa5valueEE4typeET_"],
    },
    Case {
        name: "linkage specification in namespace std",
        src: "
template <bool B> struct enable_if {}; template <> struct enable_if<true> { using type = int; };
namespace std { extern \"C++\" { template <class T> struct allocator { static constexpr bool value = true; }; } }
template <class T> typename enable_if<std::allocator<T>::value>::type inside(T) { return 0; }
void use() { inside(1); }
",
        idle: &["_ZNSaIiE5valueE"],
        clang: &[],
        gnu: &["_Z6insideIiEN9enable_ifIXsrSa5valueEE4typeET_"],
    },
    Case {
        name: "allocators of other namespaces",
        src: "
template <bool B> struct enable_if {}; template <> struct enable_if<true> { using type = int; };
namespace n { template <class T> struct allocator { static constexpr bool value = true; }; }
namespace n { namespace std { template <class T> struct allocator { static constexpr bool value = true; }; } }
extern \"C++\" { namespace k { template <class T> struct allocator { static constexpr bool value = true; }; } }
template <class T> typename enable_if<n::allocator<T>::value>::type not_std(T) { return 0; }
template <class T> typename enable_if<n::std::allocator<T>::value>::type nested_std(T) { return 0; }
template <class T> typename enable_if<k::allocator<T>::value>::type linkage(T) { return 0; }
void use() { not_std(1); nested_std(1); linkage(1); }
",
        idle: &[
            "_ZN1k9allocatorIiE5valueE",
            "_ZN1n3std9allocatorIiE5valueE",
            "_ZN1n9allocatorIiE5valueE",
        ],
        clang: &[],
        gnu: &[],
    },
    Case {
        name: "scoped names in forms that are refused",
        src: "
template <bool B, class R = void> struct enable_if {}; template <class R> struct enable_if<true, R> { using type = R; };
template <class T> struct X { static constexpr bool value = true; };
template <bool> struct B { struct a { struct b {}; }; };
template <bool> struct I {};
template <class T, T V> struct C {};
template <class T, T V> using A = C<T, V>;
template <class T, T V, class Z = C<T, (V)>> struct Passes {};
template <class T> void one_level(typename B<X<T>::value>::a*, int (&)[3]) {}
template <class T> void two_levels(typename B<X<T>::value>::a::b*, int (&)[3]) {}
template <class T> void member_pointer(typename enable_if<X<T>::value, T>::type X<int>::*) {}
template <class T> void alias_sum(typename enable_if<X<T>::value, T>::type, A<T, 1 + 2>*) {}
template <class T> void alias_not(typename enable_if<X<T>::value, T>::type, A<T, !true>*) {}
template <class T> void passed_on(typename enable_if<X<T>::value, T>::type, Passes<T, 1 + 2>*) {}
template <class T> void grouping(I<X<T>::value && X<T>::value || X<T>::value>*, I<X<T>::value && (X<T>::value || X<T>::value)>*) {}
template <class T> using Holds = typename enable_if<X<T>::value, T>::type;
template <class T, bool V = X<T>::value> struct Omits {};
template <class T> void in_alias(Holds<T>*, T, int (&)[3]) {}
template <class T> void in_default(Omits<T>*, int (&)[3]) {}
template <class T> void in_sizeof(I<sizeof(I<X<T>::value>) == 1>*, int (&)[3]) {}
template <class... T> void in_expansion(int (&)[3], I<X<T>::value>*...) {}
template <class T> void alias_alone(Holds<T>*, T*) {}
template <class T> void two_levels_alone(typename B<X<T>::value>::a::b*, T*) {}
void use() {
  int a[3]; I<true>* i = nullptr;
  in_alias<int>(nullptr, 1, a); in_default<int>(nullptr, a); in_sizeof<int>(nullptr, a);
  in_expansion<int, long>(a, i, i); alias_alone<int>(a, a); two_levels_alone<int>(nullptr, a);
  one_level<int>(nullptr, a); two_levels<int>(nullptr, a); member_pointer<int>(nullptr);
  alias_sum<int>(0, nullptr); alias_not<int>(0, nullptr); passed_on<int>(0, nullptr);
  grouping<int>(nullptr, nullptr);
}
",
        idle: &["_ZN1XIiE5valueE", "_ZN1XIlE5valueE"],
        clang: &[],
        gnu: &[
            "_Z10in_defaultIiEvP5OmitsIT_Xsr1XIS1_E5valueEERA3_i",
            "_Z12in_expansionIJilEEvRA3_iDpP1IIXsr1XIT_E5valueEE",
            "_Z8in_aliasIiEvPN9enable_ifIXsr1XIT_E5valueES2_E4typeES2_RA3_i",
            "_Z9in_sizeofIiEvP1IIXeqstS0_IXsr1XIT_E5valueEELi1EEERA3_i",
            "_Z10two_levelsIiEvPN1BIXsr1XIT_E5valueEE1a1bERA3_i",
            "_Z14member_pointerIiEvM1XIiEN9enable_ifIXsrS0_IT_E5valueES3_E4typeE",
            "_Z8groupingIiEvP1IIXooaasr1XIT_E5valuesrS3_5valuesrS3_5valueEEPS0_IXaasrS3_5valueoosrS3_5valuesrS3_5valueEE",
            "_Z9alias_notIiEvN9enable_ifIXsr1XIT_E5valueES2_E4typeEP1CIS2_XntLb1EEE",
            "_Z9alias_sumIiEvN9enable_ifIXsr1XIT_E5valueES2_E4typeEP1CIS2_XplLi1ELi2EEE",
            "_Z9one_levelIiEvPN1BIXsr1XIT_E5valueEE1aERA3_i",
            "_Z9passed_onIiEvN9enable_ifIXsr1XIT_E5valueES2_E4typeEP6PassesIS2_XplLi1ELi2EE1CIS2_XplLi1ELi2EEEE",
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
    try_parse_in(&SourceManager::new(), src, &opts)
}

/// [`try_parse`] with the caller's source manager and options.
fn try_parse_in(
    sm: &SourceManager,
    src: &str,
    opts: &ParseOptions,
) -> Result<ParsedTu, Vec<String>> {
    let (tu, errors) = parse_in(sm, src, opts);
    if errors.is_empty() { Ok(tu) } else { Err(errors) }
}

/// The unit of `src`, and the errors in it.
fn parse_opts(src: &str, opts: &ParseOptions) -> (ParsedTu, Vec<String>) {
    parse_in(&SourceManager::new(), src, opts)
}

/// [`parse_opts`] with the caller's source manager.
fn parse_in(sm: &SourceManager, src: &str, opts: &ParseOptions) -> (ParsedTu, Vec<String>) {
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    let errors: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    (tu, errors)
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
        if let Some(command) = found {
            out.push(Real { command, compiler: Compiler::gnu(v) });
        } else {
            let listed = std::env::var("KILN_REQUIRE_GNU").unwrap_or_default();
            assert!(
                !listed.split_whitespace().any(|l| l == v.to_string()),
                "KILN_REQUIRE_GNU lists {v} but g++-{v} is missing"
            );
            missing.push(format!("g++-{v}"));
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
    Ok(try_nm_kinds(real, name, src, &[])?.into_iter().map(|(_, n)| n).collect())
}

/// The symbols the object defines, compiled with `flags` too, but for the
/// labels of the assembler.
fn defined(real: &Real, name: &str, src: &str, flags: &[&str]) -> BTreeSet<String> {
    try_nm_kinds(real, name, src, flags)
        .unwrap_or_else(|e| panic!("{}: {e}", real.command))
        .into_iter()
        .filter(|(kind, n)| *kind != b'U' && !n.starts_with(".L"))
        .map(|(_, n)| n)
        .collect()
}

/// [`try_nm`], each symbol with the letter `nm` gives its kind; `flags` come
/// after the usual ones.
fn try_nm_kinds(
    real: &Real,
    name: &str,
    src: &str,
    flags: &[&str],
) -> Result<BTreeSet<(u8, String)>, String> {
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
    c.args(["-c", "-O0", "-w", "-o"]).arg(&o);
    match real.compiler.family {
        Family::Clang => c.args(["-std=c++26", "--target=x86_64-unknown-linux-gnu"]),
        // Without the names of older versions, which g++ adds as aliases.
        Family::Gnu => c.args(["-std=c++23", "-fabi-compat-version=0"]),
    };
    // g++ writes the interface of a module below the current directory.
    c.args(flags).arg(&cpp).current_dir(&dir);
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
        .filter_map(|l| Some((*l.get(17)?, l.get(19..)?.escape_ascii().to_string())))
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

/// Compares the `Ok` names of `rows` with the symbols of an object, both
/// ways.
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
        if !idle.contains(&n.as_str()) {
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
        for case in CASES {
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
    /// Kiln does not write that name.
    kept: bool,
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
        kept: false,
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
        kept: false,
    },
    Divergence {
        name: "closure in a default member initializer",
        src: "
namespace legacy { template <class T> struct Opt { int (*call)(const T&) = [](const T& v) { return int(v); }; }; }
int use() { legacy::Opt<bool> o; return o.call(true); }
",
        clang: "_ZNK6legacy3OptIbEUlRKbE_clES3_",
        gnu: &[
            (13, "_ZNK6legacy3OptIbE4callMUlRKbE_clES4_"),
            (14, "_ZNK6legacy3OptIbE4callMUlRKbE_clES4_"),
            (16, "_ZNK6legacy3OptIbE4callMUlRKbE_clES4_"),
        ],
        kept: false,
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
        kept: false,
    },
    Divergence {
        name: "explicit specialization of a static variable template",
        src: "
template <class T> static int v = 1;
template <> int v<char> = 2;
",
        clang: "_ZL1vIcE",
        gnu: &[(13, "_Z1vIcE"), (14, "_Z1vIcE"), (16, "_Z1vIcE")],
        kept: false,
    },
    Divergence {
        name: "explicit specialization of a static variable template of a namespace",
        src: "
namespace n { template <class T> static int v = 1; template <> int v<char> = 2; }
",
        clang: "_ZN1nL1vIcEE",
        gnu: &[(13, "_ZN1n1vIcEE"), (14, "_ZN1n1vIcEE"), (16, "_ZN1n1vIcEE")],
        kept: true,
    },
    // g++ 13 calls the constructor the class inherits, not one it declares.
    Divergence {
        name: "inherited default constructor",
        src: "
struct B { B(); B(int); int a; };
struct D : B { using B::B; D(D&&) = default; };
D d;
",
        clang: "_ZN1DC2Ev",
        gnu: &[(13, "_ZN1DCI21BEv")],
        kept: true,
    },
    Divergence {
        name: "inherited default constructor of a template",
        src: "
struct B { B(); B(int); int a; };
template <class T> struct F : T { using T::T; F(F&&) = default; };
F<B> f;
",
        clang: "_ZN1FI1BEC2Ev",
        gnu: &[(13, "_ZN1FI1BECI2S0_Ev")],
        kept: true,
    },
];

/// A symbol without a name: its subject's name (a type's is the symbol after
/// `_ZTI` or `_ZTS`) and the row that says why.
type Unnamed = (&'static str, &'static str, Role, Reason);

/// A program every symbol of which has a row.
struct Complete {
    name: &'static str,
    src: &'static str,
    /// The symbols that answer a Reason, for both versions of clang.
    clang: &'static [Unnamed],
    /// The same for g++ 13 and 14.
    gnu: &'static [Unnamed],
    /// Second names g++ gives a function: it makes the function twice.
    twice: &'static [&'static str],
}

const COMPLETE: &[Complete] = &[
    Complete {
        name: "closures",
        src: "
template <class T> int call(T t) { return t(1); }
int a = [](int x) { return x; }(1);
inline auto c = [](auto x) { return x; };
int (*p)(int) = c;
struct M {
  int m = [] { return 4; }();
  int d(int k = call([](int x) { return x + 1; })) { return k; }
  static inline int s = [] { return 5; }();
};
int e = M().d();
template <class T> struct TM { T m = [](T x) { return x; }(1); T f(T a = [] { return T(2); }()) { return a; } };
int g = TM<int>().f();
template <class T> int tf(T t) { auto l = [t](auto y) { static int n; return y + t + n; }; return l(t) + l(2L); }
int h = tf(1);
",
        clang: &[],
        gnu: &[
            ("_Z4callIZN1M1dEiEd_UliE_EiT_", "call", Role::Declaration, Reason::NotModelled),
            // In a class with a lambda of a static data member, or beside one
            // in a default argument.
            ("_ZNK1M1mMUlvE_clEv", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZNK1cMUlT_E_clIiEEDaS0_", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZNK2TMIiE1mMUliE_clEi", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZZ2tfIiEiT_ENKUlS0_E_clIiEEDaS0_", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZZ2tfIiEiT_ENKUlS0_E_clIlEEDaS0_", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZZN1M1dEiEd_NKUliE_clEi", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZZN2TMIiE1fEiEd_NKUlvE_clEv", "operator()", Role::Declaration, Reason::NotModelled),
            ("_ZN1cMUlT_E_4_FUNIiEEDTcldtdeLKPKS1_0EonclIS0_EscOS0_fp_EES0_", "__invoke", Role::Declaration, Reason::NotModelled),
            ("_ZZZ2tfIiEiT_ENKUlS0_E_clIiEEDaS0_E1n", "n", Role::StaticLocal, Reason::NotModelled),
            ("_ZZZ2tfIiEiT_ENKUlS0_E_clIlEEDaS0_E1n", "n", Role::StaticLocal, Reason::NotModelled),
        ],
        twice: &["_ZN1cMUlT_E_4_FUNIiEEDTcldtdeLKPKS0_0EonclIS_EscOS_fp_EES_", "_ZNK1cMUlT_E_clIiEEDaS_"],
    },
    // The second name is not only for functions of the closure type.
    Complete {
        name: "a closure type in the name of another function",
        src: "
template <class R> struct F { template <class U> static int go(U u, const R& r) { return u(r); } };
template <class T> struct O { int f = F<T>::go([](const T& t) { return t; }, T(1)); };
int k = O<int>().f;
",
        clang: &[],
        gnu: &[],
        twice: &["_ZN1FIiE2goIN1OIiE1fMUlRKiE_EEEiT_S5_", "_ZNK1OIiE1fMUlRKiE_clES2_"],
    },
    Complete {
        name: "dependent decltype",
        src: "
struct S { int m; int f() const; template <class U> U g(U) const; static int s; int operator[](int) const; };
template <class T> T&& dv();
template <class T> auto a1(T t) -> decltype(t.m) { return t.m; }
template <class T> auto a2(T) -> decltype(dv<T>().f()) { return 1; }
template <class T> auto a3(T t) -> decltype(t + 1) { return 1; }
template <class T> auto a4(T t) -> decltype(t.template g<int>(1)) { return 1; }
template <class T> auto a5(T) -> decltype(T::s) { return 1; }
template <class T, class U> auto a6(T t, U u) -> decltype(true ? t : u) { return t; }
template <class... T> auto a7(T... t) -> decltype((t + ...)) { return (t + ...); }
template <class T> auto a8(T) -> decltype(&T::f) { return &T::f; }
template <class T> auto a9(T t) -> decltype(t[1]) { return 1; }
void use(S s) { a1(s); a2(s); a3(1); a4(s); a5(s); a6(1, 2L); a7(1, 2, 3); a8(s); a9(s); }
",
        clang: &[],
        gnu: &[
            ("_Z2a1I1SEDtdtfp_1mET_", "a1", Role::Declaration, Reason::NotModelled),
            ("_Z2a2I1SEDTcldtcl2dvIT_EE1fEES1_", "a2", Role::Declaration, Reason::NotModelled),
            ("_Z2a3IiEDTplfp_Li1EET_", "a3", Role::Declaration, Reason::NotModelled),
            ("_Z2a4I1SEDTcldtfp_1gIiELi1EEET_", "a4", Role::Declaration, Reason::NotModelled),
            ("_Z2a6IilEDTquLb1Efp_fp0_ET_T0_", "a6", Role::Declaration, Reason::NotModelled),
            ("_Z2a7IJiiiEEDTfrplfp_EDpT_", "a7", Role::Declaration, Reason::NotModelled),
            ("_Z2a8I1SEDTadsrT_1fES1_", "a8", Role::Declaration, Reason::NotModelled),
            ("_Z2a9I1SEDTixfp_Li1EET_", "a9", Role::Declaration, Reason::NotModelled),
        ],
        twice: &[],
    },
    Complete {
        name: "type descriptors",
        src: "
namespace std { class type_info { public: virtual ~type_info(); }; }
struct Inc; enum E { e1 }; enum class F { f1 };
struct P { int a; virtual int f(); }; int P::f() { return 1; }
void raise(int** p) { throw p; }
template <class T> void any(T t) { throw t; }
const std::type_info* const ti[] = {
  &typeid(E), &typeid(int[4]), &typeid(void()), &typeid(Inc*), &typeid(int P::*), &typeid(const long&),
  &typeid(int (P::*)(long)) };
const void* const* q = (const void* const*)ti;
int use() {
  try { raise(nullptr); any((unsigned char***)nullptr); } catch (F) { return 1; } catch (const E* const&) { return 2; }
  return 0;
}
",
        clang: &[
            ("_ZTV1P", "P", Role::Vtable, Reason::NotComputed),
            ("_ZTI1P", "1P", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1P", "1P", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1E", "1E", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1E", "1E", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1F", "1F", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1F", "1F", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI3Inc", "3Inc", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS3Inc", "3Inc", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIP3Inc", "P3Inc", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSP3Inc", "P3Inc", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIA4_i", "A4_i", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSA4_i", "A4_i", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIFvvE", "FvvE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSFvvE", "FvvE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIFilE", "FilE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSFilE", "FilE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIM1Pi", "M1Pi", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSM1Pi", "M1Pi", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIM1PFilE", "M1PFilE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSM1PFilE", "M1PFilE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPi", "PPi", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPi", "PPi", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPh", "PPh", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPh", "PPh", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPPh", "PPPh", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPPh", "PPPh", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPK1E", "PK1E", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPK1E", "PK1E", Role::TypeinfoName, Reason::NotComputed),
        ],
        gnu: &[
            ("_ZTV1P", "P", Role::Vtable, Reason::NotComputed),
            ("_ZTI1P", "1P", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1P", "1P", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1E", "1E", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1E", "1E", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1F", "1F", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1F", "1F", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI3Inc", "3Inc", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS3Inc", "3Inc", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIP3Inc", "P3Inc", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSP3Inc", "P3Inc", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIA4_i", "A4_i", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSA4_i", "A4_i", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIFvvE", "FvvE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSFvvE", "FvvE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIFilE", "FilE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSFilE", "FilE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIM1Pi", "M1Pi", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSM1Pi", "M1Pi", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIM1PFilE", "M1PFilE", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSM1PFilE", "M1PFilE", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPi", "PPi", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPi", "PPi", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPh", "PPh", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPh", "PPh", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPPPh", "PPPh", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPPPh", "PPPh", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTIPK1E", "PK1E", Role::Typeinfo, Reason::NotComputed),
            ("_ZTSPK1E", "PK1E", Role::TypeinfoName, Reason::NotComputed),
            ("_ZL2ti", "ti", Role::Declaration, Reason::NotModelled),
        ],
        twice: &[],
    },
    Complete {
        name: "tables and temporaries",
        src: "
struct V { virtual int v(); int q; }; int V::v() { return 1; }
struct A : virtual V { virtual int m(); int a; }; int A::m() { return 1; }
struct B { virtual int b(); int c; }; int B::b() { return 1; }
struct C : B, A { int m() override; int v() override; }; int C::m() { return 2; } int C::v() { return 2; }
struct N { int x; };
template <N n> const N& param() { return n; }
const N& ref = N{1};
int use() { return param<N{2}>().x + ref.x; }
",
        clang: &[
            ("_ZTV1V", "V", Role::Vtable, Reason::NotComputed),
            ("_ZTV1A", "A", Role::Vtable, Reason::NotComputed),
            ("_ZTV1B", "B", Role::Vtable, Reason::NotComputed),
            ("_ZTV1C", "C", Role::Vtable, Reason::NotComputed),
            ("_ZTI1V", "1V", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1V", "1V", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1A", "1A", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1A", "1A", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1B", "1B", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1B", "1B", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1C", "1C", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1C", "1C", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTT1A", "A", Role::Vtt, Reason::NotComputed),
            ("_ZTT1C", "C", Role::Vtt, Reason::NotComputed),
            ("_ZTC1C16_1A", "C", Role::ConstructionVtable { base_path: None }, Reason::NotComputed),
            ("_ZThn16_N1C1mEv", "m", Role::Thunk { slot: None }, Reason::NotComputed),
            ("_ZTv0_n24_N1C1vEv", "v", Role::Thunk { slot: None }, Reason::NotComputed),
            ("_ZGR3ref_", "ref", Role::ReferenceTemporary { index: 0 }, Reason::NotComputed),
            ("_ZTAXtl1NLi2EEE", "", Role::TemplateParameterObject, Reason::NotComputed),
        ],
        gnu: &[
            ("_ZTV1V", "V", Role::Vtable, Reason::NotComputed),
            ("_ZTV1A", "A", Role::Vtable, Reason::NotComputed),
            ("_ZTV1B", "B", Role::Vtable, Reason::NotComputed),
            ("_ZTV1C", "C", Role::Vtable, Reason::NotComputed),
            ("_ZTI1V", "1V", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1V", "1V", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1A", "1A", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1A", "1A", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1B", "1B", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1B", "1B", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTI1C", "1C", Role::Typeinfo, Reason::NotComputed),
            ("_ZTS1C", "1C", Role::TypeinfoName, Reason::NotComputed),
            ("_ZTT1A", "A", Role::Vtt, Reason::NotComputed),
            ("_ZTT1C", "C", Role::Vtt, Reason::NotComputed),
            ("_ZTC1C16_1A", "C", Role::ConstructionVtable { base_path: None }, Reason::NotComputed),
            ("_ZThn16_N1C1mEv", "m", Role::Thunk { slot: None }, Reason::NotComputed),
            ("_ZTv0_n24_N1C1vEv", "v", Role::Thunk { slot: None }, Reason::NotComputed),
            ("_ZGR3ref_", "ref", Role::ReferenceTemporary { index: 0 }, Reason::NotComputed),
            ("_ZTAXtl1NLi2EEE", "", Role::TemplateParameterObject, Reason::NotComputed),
            ("_Z5paramIXtl1NLi2EEEERKS0_v", "param", Role::Declaration, Reason::NotModelled),
        ],
        twice: &[],
    },
];

/// The constant of an automatic `const` array or class object belongs to the
/// variable: g++ names it `z.0`, clang `_ZZ1hiE1z` with
/// `-fmerge-all-constants`.
#[test]
fn a_kept_constant_has_a_row() {
    let src = "
struct Q { int a, b; double c; };
int sink(const int*);
int h(int i) { const Q z = {1, 2, 3.5}; int plain[] = {1, 2, 3}; const int one = 1; return z.a + plain[i] + one; }
int k() { const int t[] = {1, 2, 3, 4}; return sink(t); }
int c() { try { k(); } catch (const Q caught) { return caught.a; } return 0; }
";
    let row = vec![(Role::StaticLocal, Err(Reason::NotComputed))];
    for c in [Compiler::clang(19), Compiler::clang(22), Compiler::gnu(13), Compiler::gnu(14)] {
        assert_eq!(answers_in(src, c, "z"), row, "{c:?}");
        assert_eq!(answers_in(src, c, "t"), row, "{c:?}");
        // Its value is the exception's, not an initializer's.
        assert_eq!(answers_in(src, c, "caught"), [], "{c:?}");
        assert_eq!(answers_in(src, c, "plain"), [], "{c:?}");
        assert_eq!(answers_in(src, c, "one"), [], "{c:?}");
    }
    let (real, _) = compilers();
    for r in &real {
        let (flags, kept): (&[&str], &[&str]) = match (r.compiler.family, r.compiler.version) {
            (Family::Clang, _) => (&["-fmerge-all-constants"], &["_ZZ1hiE1z", "_ZZ1kvE1t"]),
            (Family::Gnu, 13) => (&[], &["z.0"]),
            _ => continue,
        };
        let symbols = defined(r, "kept constant", src, flags);
        for n in kept {
            assert!(symbols.contains(*n), "{}: {n} not in {symbols:?}", r.command);
        }
    }
}

/// The patterns of `is_the_units_own`.
#[test]
fn the_units_own_symbols_are_told_by_name() {
    let own = [
        "_GLOBAL__sub_I_a",
        "_GLOBAL__sub_I.00200_a",
        "_GLOBAL__sub_D_a",
        "_GLOBAL__I_000200",
        "_Z41__static_initialization_and_destruction_0v",
        "_Z41__static_initialization_and_destruction_1v",
        "__tls_init",
        "__tls_guard",
        "__tcf_0",
        "__tcf_ZL2y5",
        "__tcfy6",
        "_ZGIW3foo",
        "_ZGIW3fooW3bazWP4part",
        "_ZGIW3foo__in_chrg",
        "_ZZ9_ZGIW3fooE9__in_chrg",
        "_ZZ21_ZGIW3fooW3bazWP4partE9__in_chrg",
        "._anon_0",
        "._anon_12",
        ".compoundliteral",
        ".compoundliteral.1",
        "__cxx_global_var_init",
        "__cxx_global_var_init.12",
        "__cxx_global_array_dtor",
        "__cxx_global_array_dtor.2",
        "__dtor_a",
        "__clang_call_terminate",
        "DW.ref.__gxx_personality_v0",
        "GCC_except_table12",
        "CSWTCH.538",
        "C.0.5",
    ];
    for n in own {
        assert!(is_the_units_own(n.as_bytes()), "{n}");
    }
    let others = [
        "a",
        "_Z1fv",
        "z.0",
        "__tls_init2",
        "C.0",
        "CSWTCH.a",
        "_ZGV1a",
        "C",
        "_ZW3foo3barv",
        "_ZZ1fvE9__in_chrg",
        "_ZZ1fE9__in_chrg",
        "_ZZ8_ZGIW3fooE9__in_chrg",
        "_ZZ9_ZGIW3fooE1x",
        "._anon_",
        "._anon_a",
        ".compoundliteral.a",
        "_ZTH2tr_",
    ];
    for n in others {
        assert!(!is_the_units_own(n.as_bytes()), "{n}");
    }
}

/// A module unit has an initializer and, when that runs something, a flag:
/// both are the unit's own.
#[test]
fn a_module_units_initializer_is_the_units_own() {
    let units = [
        ("export module foo;", "_ZGIW3foo", "_ZW3foo"),
        ("export module foo.baz:part;", "_ZGIW3fooW3bazWP4part", "_ZW3fooW3baz"),
    ];
    for (head, init, prefix) in units {
        let src = format!("{head}\nexport int bar() {{ return 1; }} int glob = bar();\n");
        for r in &compilers().0 {
            let (flags, flag): (&[&str], _) = match r.compiler.family {
                Family::Clang => (&["-x", "c++-module"], format!("{init}__in_chrg")),
                Family::Gnu => {
                    (&["-fmodules-ts", "-x", "c++"], format!("_ZZ{}{init}E9__in_chrg", init.len()))
                }
            };
            let symbols = defined(r, "module", &src, flags);
            let who = format!("{}: {symbols:?}", r.command);
            assert!(symbols.contains(init) && symbols.contains(&flag), "{who}");
            let rest: Vec<_> =
                symbols.iter().filter(|n| !is_the_units_own(n.as_bytes())).cloned().collect();
            assert_eq!(rest, [format!("{prefix}3barv"), format!("{prefix}4glob")], "{who}");
            for name in ["bar", "glob"] {
                assert_eq!(answers_in(&src, r.compiler, name).len(), 1, "{who}: {name}");
            }
        }
    }
}

/// The constant of a compound literal: `._anon_N` from g++,
/// `.compoundliteral` from clang at namespace scope.
#[test]
fn a_compound_literals_constant_is_the_units_own() {
    let src = "
int sink(const void*);
const int* p = (const int[]){1, 2, 3};
const int* q = (const int[]){4, 5, 6};
int h() { return sink((const int[]){1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12}); }
";
    for r in &compilers().0 {
        let symbols = defined(r, "compound literal", src, &[]);
        let made: &[&str] = match r.compiler.family {
            Family::Clang => &[".compoundliteral", ".compoundliteral.1"],
            Family::Gnu => &["._anon_0", "._anon_1", "._anon_2"],
        };
        for n in made {
            assert!(symbols.contains(*n), "{}: {n} not in {symbols:?}", r.command);
        }
        let names = ok_names(&unit_symbols(&parse(src, level_of(r.compiler)).ast, r.compiler));
        let rest: Vec<_> = symbols
            .iter()
            .filter(|n| !is_the_units_own(n.as_bytes()) && !names.contains(*n))
            .collect();
        assert!(rest.is_empty(), "{}: {rest:?}", r.command);
    }
}

/// g++ initializes each temporary a `thread_local` reference extends by a
/// function of its own, and guards one of an inline variable or a
/// specialization. No role is theirs: spec/abi.md names them as exceptions.
#[test]
fn the_functions_of_a_reference_temporary_have_no_row() {
    let src = "
struct N { N(); ~N(); };
thread_local const N& tr = N();
inline const N& ir = N();
const void* use() { return &ir; }
";
    let extra = ["_ZTH2tr_", "_ZGV2ir_"];
    for r in &compilers().0 {
        let symbols = defined(r, "temporary", src, &[]);
        let gnu = r.compiler.family == Family::Gnu;
        for n in extra {
            assert_eq!(symbols.contains(n), gnu, "{}: {n} in {symbols:?}", r.command);
            assert!(!is_the_units_own(n.as_bytes()), "{n}");
        }
        let tu = parse(src, level_of(r.compiler));
        let names = ok_names(&unit_symbols(&tu.ast, r.compiler));
        assert!(extra.iter().all(|n| !names.contains(*n)), "{names:?}");
        let roles = |of| -> Vec<Role> {
            answers(&tu.ast, r.compiler, of).into_iter().map(|(role, _)| role).collect()
        };
        let temporary = Role::ReferenceTemporary { index: 0 };
        let mut tr = [Role::Declaration, Role::TlsWrapper, Role::TlsInit, temporary.clone()];
        let mut ir = [Role::Declaration, Role::Guard, temporary];
        for (of, want) in [("tr", &mut tr[..]), ("ir", &mut ir[..])] {
            let mut got = roles(of);
            got.sort_by_key(|x| format!("{x:?}"));
            want.sort_by_key(|x| format!("{x:?}"));
            assert_eq!(got, want, "{of} for {}", r.command);
        }
    }
}

/// The types that have descriptor rows, by the name in the row's symbol, but
/// for those of the builtin `va_list`.
fn described(src: &str, compiler: Compiler, std: Std) -> BTreeSet<String> {
    let opts = ParseOptions {
        clang_compat: level_of(compiler),
        static_init_facts: true,
        std,
        ..ParseOptions::default()
    };
    let (tu, errors) = parse_opts(src, &opts);
    assert!(errors.is_empty(), "{errors:?} in {src}");
    let mut anon = AnonIds::default();
    unit_symbols(&tu.ast, compiler)
        .into_iter()
        .filter_map(|(s, role, n)| match (s, role) {
            (Subject::Type(t), Role::Typeinfo) => {
                assert!(matches!(n, Err(Reason::NotComputed | Reason::Dependent)), "{n:?}");
                Some(mangle::mangle_rtti(&tu.ast, &mut anon, t, ""))
            }
            _ => None,
        })
        .filter(|n| !n.contains("__va_list_tag"))
        .collect()
}

/// A program that asks for descriptors, and the types it asks for.
struct Described {
    name: &'static str,
    src: &'static str,
    std: Std,
    flag: &'static str,
    clang: &'static [&'static str],
    gnu: &'static [&'static str],
}

const DESCRIBED: &[Described] = &[
    Described {
        name: "typeid of an expression",
        src: "
namespace std { class type_info; }
enum E {}; extern E e; const void* p = &typeid(e);
",
        std: Std::Cxx23,
        flag: "",
        clang: &["1E"],
        gnu: &["1E"],
    },
    // The class is only declared: it has no row of its own.
    Described {
        name: "pointer to member of a declared class",
        src: "
namespace std { class type_info; }
enum E {}; struct Inc; const void* p = &typeid(E Inc::*);
",
        std: Std::Cxx23,
        flag: "",
        clang: &["1E", "3Inc", "M3Inc1E"],
        gnu: &["1E", "3Inc", "M3Inc1E"],
    },
    // The qualifiers of an array's elements are the array's: no descriptor of
    // an array has them, a pointer to it does.
    Described {
        name: "arrays of const",
        src: "
namespace std { class type_info; }
enum I {}; enum J {}; typedef I IA[2]; typedef const I CIA[2]; typedef J JA[2][3]; typedef const J CJA[2][3];
struct Inc; enum K {}; typedef K KA[2]; typedef const K CKA[2]; extern KA ka;
const void* p = &typeid(CIA*); const void* q = &typeid(CJA); const void* m = &typeid(CKA Inc::*);
",
        std: Std::Cxx23,
        flag: "",
        clang: &["A2_1I", "A2_A3_1J", "PA2_K1I", "3Inc", "A2_1K", "M3IncA2_K1K"],
        gnu: &["A2_1I", "A2_A3_1J", "PA2_K1I", "3Inc", "A2_1K", "M3IncA2_K1K"],
    },
    Described {
        name: "handlers of references",
        src: "
enum I {}; enum J {}; enum K {}; void ext();
typedef I IA[2]; typedef const I CIA[2]; typedef J JA[2][3]; typedef const J CJA[2][3];
extern I* ip; extern J (*jp)[3]; extern K (*kp)(int);
int e() { try { ext(); } catch (const IA& r) { return 1; } catch (CJA& r) { return 2; } catch (K (&r)(int)) { return 3; } catch (const K& r) { return 4; } return 0; }
",
        std: Std::Cxx23,
        flag: "",
        clang: &["A2_1I", "A2_A3_1J", "F1KiE", "1K"],
        gnu: &["1I", "P1I", "A3_1J", "PA3_1J", "F1KiE", "PF1KiE", "1K"],
    },
    // clang keeps the qualifiers here.
    Described {
        name: "dynamic exception specification",
        src: "
enum E {}; enum I {}; typedef const I CIA[2]; extern I* ip; extern I ia[2]; extern void (*vp)();
void f() throw(E*, CIA&, void (&)()) {}
",
        std: Std::Cxx14,
        flag: "-std=c++14",
        clang: &["1E", "P1E", "A2_K1I", "FvvE"],
        gnu: &["1E", "P1E", "1I", "P1I", "FvvE", "PFvvE"],
    },
];

/// The descriptors an object defines are those of the types with a row.
#[test]
fn the_types_asked_for_are_the_compilers() {
    let (real, _) = compilers();
    let set = |l: &[&str]| -> BTreeSet<String> { l.iter().map(|&n| n.to_owned()).collect() };
    for d in DESCRIBED {
        for (versions, family, want) in
            [(&[19, 22][..], Family::Clang, d.clang), (&[13, 14, 16][..], Family::Gnu, d.gnu)]
        {
            for &version in versions {
                let c = Compiler { family, version, abi: AbiFlags::default() };
                let got = described(d.src, c, d.std);
                assert_eq!(got, set(want), "{} for {c:?}", d.name);
            }
        }
        let flags: Vec<&str> = Some(d.flag).filter(|f| !f.is_empty()).into_iter().collect();
        for r in &real {
            let symbols = defined(r, d.name, d.src, &flags);
            let made: BTreeSet<String> =
                symbols.iter().filter_map(|n| Some(n.strip_prefix("_ZTI")?.to_owned())).collect();
            let want = if r.compiler.family == Family::Clang { d.clang } else { d.gnu };
            assert_eq!(made, set(want), "{} by {}", d.name, r.command);
        }
    }
}

/// A program whose descriptors are of types it does not write.
struct Unheld {
    name: &'static str,
    src: &'static str,
    /// Declarations that use the types left out.
    held: &'static str,
    /// The types with a row, and those without one unless `held` is there.
    clang: (&'static [&'static str], &'static [&'static str]),
    gnu: (&'static [&'static str], &'static [&'static str]),
}

const UNHELD: &[Unheld] = &[
    Unheld {
        name: "handler of an array",
        src: "
enum I {}; void ext(); typedef I IA[2];
int e() { try { ext(); } catch (const IA& r) { return 1; } return 0; }
",
        held: "extern I* ip;",
        clang: (&["A2_1I"], &[]),
        gnu: (&["1I"], &["P1I"]),
    },
    Unheld {
        name: "handler of a function",
        src: "
enum I {}; enum J {}; void ext();
int e() { try { ext(); } catch (I (&r)(int)) { return 1; } catch (const J (&s)[3]) { return 2; } return 0; }
",
        held: "extern I (*fp)(int); extern J* jp; extern J ja[3];",
        clang: (&["F1IiE"], &["A3_1J"]),
        gnu: (&["F1IiE", "1J"], &["PF1IiE", "P1J"]),
    },
    Unheld {
        name: "handler of an array of qualified elements",
        src: "
enum I {}; enum J {}; void ext();
int e() { try { ext(); } catch (volatile I (&r)[2]) { return 1; } catch (J* const (&s)[3]) { return 2; } return 0; }
",
        held: "extern I* ip; extern I ia[2]; extern J** jpp; extern J* jpa[3];",
        clang: (&[], &["A2_1I", "A3_P1J"]),
        gnu: (&["1I", "P1J", "1J"], &["P1I", "PP1J"]),
    },
    // g++ takes the reference for a pointer to the function type without
    // `noexcept`.
    Unheld {
        name: "handler of a noexcept function",
        src: "
enum I {}; void ext();
int e() { try { ext(); } catch (I (&r)() noexcept) { return 1; } return 0; }
",
        held: "extern I (*fp)();",
        clang: (&["DoF1IvE"], &[]),
        gnu: (&[], &["PF1IvE", "F1IvE"]),
    },
    Unheld {
        name: "pointer to an array",
        src: "
namespace std { class type_info; } enum I {};
const std::type_info& f() { return typeid(const I (*)[2]); }
",
        held: "extern I ia[2];",
        clang: (&["PA2_K1I"], &["A2_1I"]),
        gnu: (&["PA2_K1I"], &["A2_1I"]),
    },
    Unheld {
        name: "pointer to an array of unknown bound",
        src: "
namespace std { class type_info; } enum I {};
const std::type_info& f() { return typeid(const I (*)[]); }
",
        held: "extern I a[];",
        clang: (&["PA_K1I"], &["A_1I"]),
        gnu: (&["PA_K1I"], &["A_1I"]),
    },
    Unheld {
        name: "pointer to a noexcept function",
        src: "
enum I {}; struct S { I m() noexcept; }; I f(int) noexcept; I (*p)(int) noexcept = f;
void t1() { throw p; } void t2() { throw &S::m; }
void t3() { try { t1(); } catch (I (*)(int) noexcept) {} }
",
        held: "I g(int); I h();",
        clang: (&["1S", "PDoF1IiE", "M1SDoF1IvE"], &["F1IiE", "F1IvE"]),
        gnu: (&["1S", "PDoF1IiE", "M1SDoF1IvE"], &["F1IiE", "F1IvE"]),
    },
    // The qualifiers of a member function are part of the function type for
    // clang and not for g++.
    Unheld {
        name: "pointer to a qualified member function",
        src: "
namespace std { class type_info; } enum I {}; struct S {};
const std::type_info& f() { return typeid(I (S::*)() const); }
const std::type_info& g() { return typeid(I (S::*)(int) & noexcept); }
",
        held: "I h(); I k(int); typedef I L(int) &;",
        clang: (&["1S", "M1SKF1IvE", "KF1IvE", "M1SDoF1IiRE"], &["F1IiRE"]),
        gnu: (&["1S", "M1SKF1IvE", "M1SDoF1IiRE"], &["F1IvE", "F1IiE"]),
    },
];

/// A descriptor of a type the unit does not hold has no row, and nothing
/// stands for it: every row is of a descriptor the compilers define. With a
/// declaration that uses the type the row is there.
#[test]
fn a_descriptor_of_a_type_the_unit_does_not_hold_has_no_row() {
    let set = |l: &[&str]| -> BTreeSet<String> { l.iter().map(|&n| n.to_owned()).collect() };
    let (real, _) = compilers();
    for u in UNHELD {
        let held = format!("{}{}\n", u.src, u.held);
        for c in [
            Compiler::clang(19),
            Compiler::clang(22),
            Compiler::gnu(13),
            Compiler::gnu(14),
            Compiler::gnu(16),
        ] {
            let (rows, without) = if c.family == Family::Clang { u.clang } else { u.gnu };
            let all: BTreeSet<String> = set(rows).union(&set(without)).cloned().collect();
            assert_eq!(described(u.src, c, Std::Cxx23), set(rows), "{} for {c:?}", u.name);
            assert_eq!(described(&held, c, Std::Cxx23), all, "{}, held, for {c:?}", u.name);
            for r in real.iter().filter(|r| r.compiler == c) {
                for src in [u.src, &held] {
                    let made: BTreeSet<String> = defined(r, u.name, src, &[])
                        .iter()
                        .filter_map(|n| Some(n.strip_prefix("_ZTI")?.to_owned()))
                        .collect();
                    assert_eq!(made, all, "{} by {}", u.name, r.command);
                }
            }
        }
    }
}

/// Neither a dependent type nor the type of an operand or a handler in error
/// has a descriptor.
#[test]
fn a_type_without_a_descriptor_has_no_row() {
    let src = "
namespace std { class type_info; }
enum I {}; extern I* ip;
template <class T> const void* g(T* t) { try { throw t; } catch (T) {} return &typeid(T*); }
template <int N> void h() { try {} catch (I (&r)[N]) {} }
";
    for c in [Compiler::clang(22), Compiler::gnu(13)] {
        assert_eq!(described(src, c, Std::Cxx23), BTreeSet::new(), "{c:?}");
    }
    let src = "int f() { try { throw 1; } catch (Unknown u) { return 1; } return 0; }";
    let (tu, errors) = parse_opts(src, &ParseOptions::default());
    assert_eq!(errors.len(), 1, "{errors:?}");
    let asked: Vec<_> = unit_symbols(&tu.ast, Compiler::clang(22))
        .into_iter()
        .filter_map(|(s, role, _)| match s {
            Subject::Type(t) if role == Role::Typeinfo => Some(t),
            _ => None,
        })
        .filter(|&t| tu.ast.types.as_record(t).is_none())
        .collect();
    assert_eq!(asked, [kiln_ast::ids::QualType::INT]);
    let src = "void j() { try {} catch (Nope (&r)[2]) {} }";
    let (tu, errors) = parse_opts(src, &ParseOptions::default());
    assert!(!errors.is_empty(), "{src} has an error");
    for c in [Compiler::clang(22), Compiler::gnu(13)] {
        let mut anon = AnonIds::default();
        let types: Vec<_> = unit_symbols(&tu.ast, c)
            .into_iter()
            .filter_map(|(s, ..)| match s {
                Subject::Type(t) => Some(mangle::mangle_rtti(&tu.ast, &mut anon, t, "")),
                Subject::Decl(_) => None,
            })
            .filter(|n| !n.contains("__va_list_tag"))
            .collect();
        assert_eq!(types, [""; 0], "{c:?}");
    }
}

/// The shapes beside the two refusals for inherited constructors, which the
/// compilers name as kiln does.
#[test]
fn a_constructor_beside_an_inherited_one_keeps_its_name() {
    const CLANG: &[Compiler] = &[
        Compiler { family: Family::Clang, version: 19, abi: NO_FLAGS },
        Compiler { family: Family::Clang, version: 22, abi: NO_FLAGS },
    ];
    const NO_FLAGS: AbiFlags = AbiFlags { fabi_version: None, clang_abi_compat: None };
    let kept: [(&str, &[Compiler], &str); 4] = [
        // g++ from 14 on declares the default constructor.
        (
            "struct B { B(); B(int); int a; }; struct D : B { using B::B; D(D&&) = default; }; D d;",
            &[Compiler::gnu(14), Compiler::gnu(16)],
            "_ZN1DC1Ev",
        ),
        // Not a default constructor.
        (
            "struct B { B(); B(int); B(const B&); int a; }; struct D : B { using B::B; D(int, int) : B(1) {} }; D d(1, 2); D e(d);",
            &[Compiler::gnu(13)],
            "_ZN1DC1ERKS_",
        ),
        // No other constructor is declared.
        (
            "struct B { B(); B(int); int a; }; struct D : B { using B::B; }; D d;",
            &[Compiler::gnu(13)],
            "_ZN1DC1Ev",
        ),
        // A specialization with a parameter.
        (
            "struct T { template <class U> T(U) {} }; struct DT : T { using T::T; }; DT dt(1);",
            CLANG,
            "_ZN2DTCI21TIiEET_",
        ),
    ];
    let (real, _) = compilers();
    for (src, by, name) in kept {
        for &c in by {
            let names = ok_names(&unit_symbols(&parse(src, level_of(c)).ast, c));
            assert!(names.contains(name), "{name} for {c:?}: {names:?}");
        }
        for r in real.iter().filter(|r| by.contains(&r.compiler)) {
            let symbols = defined(r, "beside inherited", src, &[]);
            assert!(symbols.contains(name), "{}: {name} not in {symbols:?}", r.command);
        }
    }
}

/// An inherited constructor template whose specialization has only the `...`
/// for a parameter: clang declares a default constructor, which kiln's AST
/// does not have. spec/abi.md names it as an exception.
#[test]
fn an_inherited_constructor_with_only_an_ellipsis_is_a_divergence() {
    let shapes = [
        ("template <class... T> B(T..., ...) {}", "_ZN1DCI21BIJEEEDpT_z"),
        ("template <class T = int> B(...) {}", "_ZN1DCI21BIiEEz"),
    ];
    for (ctor, inherited) in shapes {
        let src = format!(
            "struct B {{ {ctor} }}; struct D : B {{ using B::B; D(D&&) = default; }}; D d;"
        );
        for c in [Compiler::clang(19), Compiler::clang(22)] {
            let tu = parse(&src, c.version);
            let rows = unit_symbols(&tu.ast, c);
            let names = ok_names(&rows);
            assert!(!names.contains(inherited) && !names.contains("_ZN1DC2Ev"), "{names:?}");
            let refused = rows
                .iter()
                .filter(|(s, role, n)| {
                    matches!(s, Subject::Decl(d) if tu.ast.decls.inherited_ctor(*d).is_some())
                        && *role == Role::StructorVariant(Structor::Base)
                        && *n == Err(Reason::KnownDivergence)
                })
                .count();
            assert_eq!(refused, 1, "{ctor} for {c:?}");
        }
        for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
            let symbols = defined(r, "only an ellipsis", &src, &[]);
            assert!(symbols.contains("_ZN1DC2Ev"), "{}: {symbols:?}", r.command);
            assert!(!symbols.contains(inherited), "{}: {symbols:?}", r.command);
        }
    }
}

/// Arguments for the `...` of an inherited constructor: clang calls the
/// base's constructor in place, so the inherited one has no symbol.
#[test]
fn an_inherited_constructor_called_through_its_ellipsis_has_no_symbol() {
    let shapes = [
        ("template <class T = int> B(...) {}", "_ZN1BC2IiEEz", "_ZN1DCI21BIiEEz"),
        ("template <class... T> B(T..., ...) {}", "_ZN1BC2IJiEEEDpT_z", "_ZN1DCI21BIJiEEEDpT_z"),
        ("B(...) {}", "_ZN1BC2Ez", "_ZN1DCI21BEz"),
        ("B(int, ...) {}", "_ZN1BC2Eiz", "_ZN1DCI21BEiz"),
    ];
    for (ctor, base, inherited) in shapes {
        let src = format!(
            "struct B {{ {ctor} }}; struct D : B {{ using B::B; D(D&&) = default; }}; D d(1);"
        );
        for c in [Compiler::clang(19), Compiler::clang(22)] {
            let names = ok_names(&unit_symbols(&parse(&src, c.version).ast, c));
            assert!(names.contains(base), "{c:?}: {names:?}");
            assert!(!names.contains(inherited), "{c:?}: {names:?}");
        }
        for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
            let symbols = defined(r, "ellipsis", &src, &[]);
            let own: Vec<_> = symbols.iter().filter(|n| n.starts_with("_ZN")).collect();
            assert_eq!(own, [base], "{}", r.command);
        }
    }
}

/// clang has no symbol for an inherited constructor declared with `...`, also
/// where no argument is passed for the `...`. g++ has one, which is not
/// modelled. Without the `...` the name is a symbol and stays `Ok`.
#[test]
fn an_inherited_constructor_with_an_ellipsis_is_a_divergence() {
    // The constructor, the mangled end of its name, whether clang has it.
    let shapes = [
        ("template <class T = int> B(int = 1, ...) {}", "1BIiEEiz", false),
        ("B(int = 1, ...) {}", "1BEiz", false),
        ("template <class T = int> B(T = 3) {}", "1BIiEET_", true),
        ("B(int = 1) {}", "1BEi", true),
    ];
    for (ctor, of, named) in shapes {
        let src = format!(
            "struct B {{ {ctor} }}; struct D : B {{ using B::B; D(D&&) = default; }}; D d; D e(5);"
        );
        let base = format!("_ZN1DCI2{of}");
        for c in [Compiler::clang(19), Compiler::clang(22), Compiler::gnu(13), Compiler::gnu(14)] {
            let tu = parse(&src, level_of(c));
            let rows = unit_symbols(&tu.ast, c);
            let got: Vec<_> = rows
                .iter()
                .filter(|(s, role, _)| {
                    matches!(s, Subject::Decl(d) if tu.ast.decls.inherited_ctor(*d).is_some())
                        && *role == Role::StructorVariant(Structor::Base)
                })
                .map(|(_, _, n)| n.as_ref().map(text).map_err(|&r| r))
                .collect();
            let want = match c.family {
                Family::Clang if named => Ok(base.clone()),
                Family::Clang => Err(Reason::KnownDivergence),
                Family::Gnu => Err(Reason::NotModelled),
            };
            assert_eq!(got, [want], "{ctor} for {c:?}");
            let refused = !named || c.family == Family::Gnu;
            let names = ok_names(&rows);
            assert!(!refused || !names.iter().any(|n| n.contains("DCI")), "{c:?}: {names:?}");
        }
        for r in &compilers().0 {
            let symbols = defined(r, "inherited ellipsis", &src, &[]);
            let has = named || r.compiler.family == Family::Gnu;
            assert_eq!(symbols.contains(&base), has, "{ctor} by {}: {symbols:?}", r.command);
            assert_eq!(symbols.iter().any(|n| n.contains("DCI")), has, "{}", r.command);
        }
    }
}

/// The one inherited constructor with `...` that clang calls by its name is
/// that of a virtual base, from a class derived further: its arguments are
/// not passed. It is refused with the others.
#[test]
fn an_inherited_constructor_of_a_virtual_base_is_refused_with_its_ellipsis() {
    let src = "
struct V { V(int, ...) {} };
struct D : virtual V { using V::V; };
struct F : D { using D::D; F() : V(1), D(2) {} };
F f;
";
    for r in compilers().0.iter().filter(|r| r.compiler.family == Family::Clang) {
        let names = ok_names(&unit_symbols(&parse(src, r.compiler.version).ast, r.compiler));
        assert!(!names.iter().any(|n| n.contains("CI")), "{names:?}");
        let symbols = defined(r, "virtual ellipsis", src, &[]);
        let made: Vec<_> = symbols.iter().filter(|n| n.contains("CI")).collect();
        assert_eq!(made, ["_ZN1DCI21VEiz"], "{}", r.command);
    }
}

/// Every symbol an object defines has a row: its name, or the Reason of the
/// entity it belongs to.
#[test]
fn every_defined_symbol_has_a_row() {
    let (real, _) = compilers();
    let mut bad = Vec::new();
    for r in real.iter().filter(|r| r.compiler.version != 16) {
        for case in COMPLETE {
            let unnamed = match r.compiler.family {
                Family::Clang => case.clang,
                Family::Gnu => case.gnu,
            };
            let who = format!("{} {}", r.command, case.name);
            let tu = parse(case.src, level_of(r.compiler));
            let rows = unit_symbols(&tu.ast, r.compiler);
            let names = ok_names(&rows);
            // With the second names, as g++ 13 and 14 make them by default.
            let flags: &[&str] = match r.compiler.family {
                Family::Clang => &[],
                Family::Gnu => &["-fabi-compat-version=11"],
            };
            let symbols = defined(r, case.name, case.src, flags);
            let defined: BTreeSet<&str> = symbols
                .iter()
                .map(String::as_str)
                .filter(|n| !is_the_units_own(n.as_bytes()))
                .collect();
            let listed: BTreeSet<&str> =
                unnamed.iter().map(|&(n, ..)| n).chain(case.twice.iter().copied()).collect();
            for n in &defined {
                if !names.contains(*n) && !listed.contains(n) {
                    bad.push(format!("{who}: {n} has no row"));
                }
            }
            // As many rows as symbols: two closures are two call operators.
            let mut anon = AnonIds::default();
            let mut open: Vec<_> = rows
                .iter()
                .filter_map(|(s, role, n)| {
                    let of = match *s {
                        Subject::Decl(d) => mangle::decl_name(&tu.ast, d),
                        Subject::Type(t) => mangle::mangle_rtti(&tu.ast, &mut anon, t, ""),
                    };
                    Some((of, role, n.as_ref().err()?))
                })
                .collect();
            for (n, of, role, reason) in unnamed {
                if !defined.contains(n) {
                    bad.push(format!("{who}: {n} is listed, but no symbol"));
                }
                let row = open.iter().position(|(o, x, e)| o == of && *x == role && *e == reason);
                match row {
                    Some(i) => drop(open.swap_remove(i)),
                    None => bad.push(format!("{who}: no {role:?} of {of} says {reason:?} for {n}")),
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The reason for `subject` in `role`.
fn answer<'r>(rows: &'r [UnitSymbol], s: Subject, role: &Role) -> &'r Result<SymbolName, Reason> {
    let row = rows.iter().find(|(x, r, _)| *x == s && r == role);
    &row.expect("the subject is listed for g++ too").2
}

/// Clang's name of each divergent form is given for clang; for g++ the same
/// entity has the name of g++, or answers `KnownDivergence` where that is not
/// written. That the compilers do name it so is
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
            for &(v, name) in d.gnu {
                let gnu = unit_symbols(&tu.ast, Compiler::gnu(v));
                let got = answer(&gnu, *subject, role);
                match got {
                    Ok(n) if !d.kept => assert_eq!(n.as_bytes(), name.as_bytes(), "{}", d.name),
                    Err(Reason::KnownDivergence) if d.kept => {}
                    _ => panic!("{} for g++ {v}: {got:?}", d.name),
                }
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

/// A member of a dependent type in an expression of a signature: what stands
/// beside it and no differential test proves equal keeps its reason, and is
/// never named.
#[test]
fn a_scoped_name_beside_another_form_keeps_its_reason() {
    use Reason::{KnownDivergence, NotModelled};
    let case = CASES.iter().find(|c| c.name == "scoped names that keep a reason").expect("case");
    let tu = parse(case.src, 22);
    let want = [
        ("unused_alias", KnownDivergence),
        ("unused_in_third", KnownDivergence),
        ("class_member", KnownDivergence),
        ("nest_and_type", KnownDivergence),
        ("call_template", KnownDivergence),
        ("cast", KnownDivergence),
        ("minus", KnownDivergence),
        ("literal_long", KnownDivergence),
        ("parameter", NotModelled),
        ("size", NotModelled),
        ("dec_paren", NotModelled),
        ("dec_and", NotModelled),
        ("no_scoped_name", NotModelled),
        ("no_scoped_type", NotModelled),
        ("lit_dep", KnownDivergence),
        ("lit_dep_paren", KnownDivergence),
        ("lit_dep_bool", KnownDivergence),
        ("lit_dep_arg", KnownDivergence),
        ("lit_dep_result", KnownDivergence),
        ("lit_member", KnownDivergence),
        ("lit_default", KnownDivergence),
        ("lit_alias_dep", KnownDivergence),
        ("lit_alias_bool", KnownDivergence),
        ("lit_convert", KnownDivergence),
        ("lit_convert_sum", KnownDivergence),
        ("al_value", KnownDivergence),
        ("al_call", KnownDivergence),
        ("al_type", KnownDivergence),
        ("al_member", KnownDivergence),
        ("al_alias", KnownDivergence),
        ("al_default", KnownDivergence),
        ("un_minus", KnownDivergence),
        ("un_tilde", KnownDivergence),
        ("un_plus", KnownDivergence),
        ("parens", KnownDivergence),
        ("kw_member", KnownDivergence),
        ("al_par", KnownDivergence),
        ("al_in", KnownDivergence),
        ("kw_parameter", KnownDivergence),
        ("al_dec", NotModelled),
        ("op_call_operator", NotModelled),
        ("op_index", NotModelled),
        ("op_convert", NotModelled),
        ("op_plus", NotModelled),
        ("in_function", NotModelled),
        ("in_array", NotModelled),
    ];
    for version in [13, 14, 16] {
        for (name, reason) in want {
            let got: Vec<_> = answers(&tu.ast, Compiler::gnu(version), name)
                .into_iter()
                .map(|(_, r)| r)
                .filter(|r| *r != Err(Reason::Dependent))
                .collect();
            assert_eq!(got, [Err(reason)], "{name} for g++ {version}");
        }
    }
}

/// The answers for the declarations of `src` whose name is `name`.
fn answers(ast: &Ast, compiler: Compiler, name: &str) -> Vec<(Role, Result<String, Reason>)> {
    unit_symbols(ast, compiler)
        .into_iter()
        .filter(|(s, _, _)| matches!(s, Subject::Decl(d) if mangle::decl_name(ast, *d) == name))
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
                            .is_some_and(|x| mangle::decl_name(&tu.ast, x) == class)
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
    // A default constructor beside an inherited constructor template that
    // takes no arguments.
    Apart {
        levels: &[19, 22],
        src: "
struct B { template <class... T> B(T...) {} };
struct D : B { using B::B; D(D&&) = default; };
D d;
",
        of: "",
        clang: "_ZN1DC2Ev",
        kiln: "_ZN1DCI21BIJEEEDpT_",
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
                    let name = mangle::decl_name(&tu.ast, *d);
                    println!("reason {who}: {reason:?} {role:?} {name}");
                }
            }
        }
    }
}

/// The reasons of the function templates `want` names in `src`, for every
/// g++.
fn assert_refused(src: &str, want: &[(&str, Reason)]) {
    let tu = parse(src, 22);
    for version in [13, 14, 16] {
        for &(name, reason) in want {
            let got: Vec<_> = answers(&tu.ast, Compiler::gnu(version), name)
                .into_iter()
                .map(|(_, r)| r)
                .filter(|r| *r != Err(Reason::Dependent))
                .collect();
            assert_eq!(got, [Err(reason)], "{name} for g++ {version}");
        }
    }
}

/// `std::allocator` is recognized through a linkage specification, around
/// the namespace or in it, and the forms that are not looked into are
/// `NotModelled`.
#[test]
fn a_scoped_name_in_a_refused_form_has_its_reason() {
    use Reason::{KnownDivergence, NotModelled};
    let src = |name: &str| CASES.iter().find(|c| c.name == name).expect("case").src;
    assert_refused(
        src("std allocator declared in a linkage specification"),
        &[("around", KnownDivergence)],
    );
    assert_refused(src("linkage specification in namespace std"), &[("inside", KnownDivergence)]);
    assert_refused(
        src("scoped names in forms that are refused"),
        &[
            ("one_level", KnownDivergence),
            ("two_levels", NotModelled),
            ("member_pointer", NotModelled),
            ("alias_sum", KnownDivergence),
            ("alias_not", KnownDivergence),
            ("passed_on", KnownDivergence),
            ("grouping", KnownDivergence),
            ("in_alias", NotModelled),
            ("in_default", NotModelled),
            ("in_sizeof", NotModelled),
            ("in_expansion", NotModelled),
        ],
    );
    // An expression pack expands inside the template argument.
    let expression_pack = "
template <bool B, class R = void> struct enable_if {};
template <class R> struct enable_if<true, R> { using type = R; };
template <class T> struct X { static constexpr bool value = true; };
template <bool... V> struct Bv {};
template <class... T> void f(Bv<X<T>::value...>*) {}
void u() { Bv<true, true>* p = nullptr; f<int, long>(p); }
";
    assert_refused(expression_pack, &[("f", KnownDivergence)]);
}

/// An alias template whose parameter has a dependent type can pass the
/// argument on to one of a known type: g++ writes the expression
/// (`XplLi1ELi2EE`), the mangler the constant (`Li3E`).
#[test]
fn an_operator_through_an_alias_template_is_refused() {
    let src = "
template <bool B, class R = void> struct enable_if {}; template <class R> struct enable_if<true, R> { using type = R; };
template <class T> struct X { static constexpr bool value = true; };
template <class T, int N> struct K2 {};
template <class T, T V> using A = K2<T, V>;
template <class T> void f(typename enable_if<X<T>::value, T>::type, A<T, 1 + 2>*) {}
void use() { f<int>(0, nullptr); }
";
    assert_refused(src, &[("f", Reason::KnownDivergence)]);
}

/// A parameter passed through an alias can have been converted already.
/// It is no longer the bare parameter that g++ and clang write alike.
#[test]
fn a_parameter_converted_by_an_alias_is_refused() {
    let src = "
template <bool B, class T = void> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T, T V> struct C { static const bool value = true; };
template <class T, char N> using A = C<T, N>;
template <class T, int M> static typename EI<A<T, M>::value, T>::type c0(T v) { return v; }
void use() { c0<char, 1>('a'); }
";
    assert_refused(src, &[("c0", Reason::KnownDivergence)]);
}
