// [temp.alias], [temp.pre]/2, [dcl.typedef], [dcl.attr.grammar], and GNU
// attribute extension (WP-4919): namespace-scope alias templates with leading
// GNU `__attribute__((...))` specifiers after the template head are accepted
// (GNU specifiers are parsed for syntax and parse-time argument checks only
// and dropped without semantic attribute handlers, argument-count checks, or
// unknown-attribute/subject warnings), mixed C++11/`alignas` runs still
// diagnose `an attribute list cannot appear here`, templated non-alias `using`
// declarations/directives with leading GNU attributes still diagnose
// `cannot template a using declaration`/`directive`, non-template attributed
// alias/using-enum declarations likewise suppress semantic attribute checks on
// dropped leading runs while preserving parse-time checks and non-alias
// using-declaration/directive checks, and class-scope member templates with
// leading GNU attributes before `using` match clang 19 and clang 22's
// member-declaration diagnostic.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

enum class E { a };
namespace N { int x; int y; }
struct B { int m; };
struct [[deprecated("dep")]] Dep {};

// Namespace scope: valid alias templates with leading GNU attributes.
template<class T> __attribute__((unused)) using AT1 = T;
template<class T> __attribute__((deprecated("old"))) using AT2 = T;
template<class T> __attribute__(()) using AT3 = T;
template<class T> __attribute__((unused)) __attribute__((deprecated("d"))) using AT4 = T;
template<class T> __attribute__((unused, deprecated("d"))) using AT5 = T;
template<class T> __attribute__((bogus_gnu_attr)) using AT6 = T;
template<class T> requires true __attribute__((unused)) using AT7 = T;
template<int K> __attribute__((unused)) using AT8 = int[K];
template<template<class> class TT, class T> __attribute__((unused)) using AT9 = TT<T>;
template<class T> __attribute__((unused)) using AT10 [[maybe_unused]] = T;
template<class T> __attribute__((aligned(8))) using AT11 = T;

// Dropped leading GNU attributes run no semantic argument checks (matching
// clang's ParseSingleDeclarationAfterTemplate, which never passes them to
// ProcessDeclAttributeList).
template<class T> __attribute__((aligned(3))) using ATAl3 = T;
template<class T> __attribute__((aligned(-1))) using ATAlNeg = T;
template<class T> __attribute__((aligned(1.5))) using ATAlFloat = T;
template<class T> __attribute__((aligned(8, 16))) using ATAl2 = T;
template<class T> __attribute__((aligned())) using ATAlEmpty = T;
template<class T> __attribute__((address_space(-1))) using ATAddrNeg = T;
template<class T> __attribute__((address_space(1.5))) using ATAddrFloat = T;
template<class T> __attribute__((address_space())) using ATAddrEmpty = T;
template<class T> __attribute__((unused, aligned(3))) using ATUnusedAl3 = T;
template<class T> __attribute__((vector_size(3))) using ATVecSize = T;
template<class T> __attribute__((ext_vector_type(0))) using ATExtVec = T;
template<class T> __attribute__((packed(1))) using ATPacked1 = T;
template<class T> __attribute__((unused(1))) using ATUnused1 = T;
template<class T> __attribute__((format(bogus, 1, 2))) using ATFormat = T;
template<class T> __attribute__((nonnull(0))) using ATNonnull = T;
template<class T> __attribute__((alloc_size(0))) using ATAllocSize = T;
template<class T> __attribute__((visibility("bogus"))) using ATVis = T;
template<class T> __attribute__((deprecated("a", "b", "c"))) using ATDep3 = T;
template<class T> __attribute__((section())) using ATSec0 = T;
template<class T> __attribute__((target("fpmath=bogus"))) using ATTarget = T;
template<class T> __attribute__((no_builtin("bogus"))) using ATNoBuiltin = T;
template<class T> __attribute__((matrix_type(1, 2))) using ATMatrix = T;

extern "C++" {
  template<class T> __attribute__((unused)) using ExtAT = T;
}
namespace M {
  template<class T> __attribute__((unused)) using NsAT = T;
}

// Delayed-deprecation drop on GNU-attributed alias templates.
template<class T> __attribute__((unused)) using AD1 = Dep;
template<class T = Dep> __attribute__((unused)) using AD2 = T;

// Parse-time GNU attribute argument checks are still diagnosed while
// recovering the alias template.
template<class T> __attribute__((deprecated(123))) using ATBadArg = T; // expected-error {{expected string literal as argument of 'deprecated' attribute}}
template<class T> __attribute__((deprecated("a", 123))) using ATBadArg2 = T; // expected-error {{expected string literal as argument of 'deprecated' attribute}}
template<class T> __attribute__((section(1))) using ATBadSec = T; // expected-error {{expected string literal as argument of 'section' attribute}}
template<class T> __attribute__((visibility(123))) using ATBadVis = T; // expected-error {{expected string literal as argument of 'visibility' attribute}}
template<class T> __attribute__((aligned(bogus_id))) using ATBadId = T; // expected-error {{use of undeclared identifier 'bogus_id'}}
template<class T> __attribute__((unused(bogus_id))) using ATBadId2 = T; // expected-error {{use of undeclared identifier 'bogus_id'}}
template<int... Ns> __attribute__((aligned(Ns))) using ATBadPack = int; // expected-error {{expression contains unexpanded parameter pack 'Ns'}}

// Mixed GNU and C++11/`alignas` prefixes before alias templates still error
// at the C++11/`alignas` list without running semantic attribute checks, and
// recover the alias template.
template<class T> __attribute__((unused)) [[maybe_unused]] using Mix1 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> [[maybe_unused]] __attribute__((unused)) using Mix2 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> __attribute__((unused)) [[]] using Mix3 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> __attribute__((unused)) [[bogus_cxx11]] using Mix4 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> [[maybe_unused]] __attribute__((unused)) [[nodiscard]] using Mix5 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> __attribute__((unused)) alignas(8) using Mix6 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> alignas(8) __attribute__((unused)) using Mix7 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> __attribute__((aligned(3))) [[gnu::aligned(3)]] using Mix8 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> __attribute__((aligned(3))) alignas(3) using Mix9 = T; // expected-error {{an attribute list cannot appear here}}

// Verify alias templates are declared and usable without spurious warnings.
template<class T> struct Box { T value; };
AT1<int> a1;
AT2<int> a2;
AT3<int> a3;
AT4<int> a4;
AT5<int> a5;
AT6<int> a6;
AT7<int> a7;
AT8<4> a8;
AT9<Box, int> a9;
AT10<int> a10;
static_assert(alignof(AT11<char>) == 1);
ATAl3<int> aal3;
ATAlNeg<int> aalneg;
ATAlFloat<int> aalflt;
ATAddrNeg<int> aaddrneg;
ATUnusedAl3<int> aunusedal3;
ExtAT<int> ea;
M::NsAT<double> na;
AD1<int> ad1;
AD2<> ad2;
ATBadArg<int> ab;
ATBadSec<int> abs;
ATBadId<int> abi;
Mix1<int> m1;
Mix2<int> m2;
Mix3<int> m3;
Mix4<int> m4;
Mix5<int> m5;
Mix6<int> m6;
Mix7<int> m7;
Mix8<int> m8;
Mix9<int> m9;

// Namespace scope: templated non-alias `using` with leading GNU attributes
// (and mixed GNU + C++11/`alignas`) still error per [temp.pre]/2 without
// running semantic checks on dropped leading GNU runs.
template<class T> __attribute__((unused)) using N::x; // expected-error {{cannot template a using declaration}}
template<class T> __attribute__((unused)) using N::x, N::y; // expected-error {{cannot template a using declaration}} expected-error {{expected unqualified-id}}
template<class T> __attribute__((unused)) using namespace N; // expected-error {{cannot template a using directive}}
template<class T> __attribute__((unused)) using enum E; // expected-error {{cannot template a using declaration}}
template<class T> __attribute__((bogus_gnu)) using N::x; // expected-error {{cannot template a using declaration}}
template<class T> __attribute__((bogus_gnu)) using namespace N; // expected-error {{cannot template a using directive}}
template<class T> __attribute__((aligned(3))) using N::x; // expected-error {{cannot template a using declaration}}
template<class T> __attribute__((aligned(3))) using namespace N; // expected-error {{cannot template a using directive}}
template<class T> __attribute__((aligned(3))) using enum E; // expected-error {{cannot template a using declaration}}
template<class T> __attribute__((deprecated(123))) using N::x; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{cannot template a using declaration}}
template<class T> __attribute__((deprecated(123))) using namespace N; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{cannot template a using directive}}
template<class T> __attribute__((aligned(3))) [[gnu::aligned(3)]] using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
template<class T> __attribute__((unused)) [[maybe_unused]] using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
template<class T> [[maybe_unused]] __attribute__((unused)) using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
template<class T> __attribute__((unused)) [[nodiscard]] using namespace N; // expected-error {{cannot template a using directive}} expected-warning {{'nodiscard' attribute only applies to}}
template<class T> [[nodiscard]] __attribute__((unused)) using namespace N; // expected-error {{cannot template a using directive}} expected-warning {{'nodiscard' attribute only applies to}}
template<class T> __attribute__((bogus_gnu)) [[bogus_cxx11]] using namespace N; // expected-error {{cannot template a using directive}} expected-warning {{unknown attribute 'bogus_cxx11' ignored}}
template<class T> [[bogus_cxx11]] __attribute__((bogus_gnu)) using namespace N; // expected-error {{cannot template a using directive}} expected-warning {{unknown attribute 'bogus_cxx11' ignored}}
template<class T> alignas(8) __attribute__((unused)) using namespace N; // expected-error {{cannot template a using directive}} expected-error {{'alignas' attribute only applies to variables, data members and tag types}}
template<class T> __attribute__((unused)) alignas(8) using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}

// Non-template namespace scope ([dcl.typedef], [dcl.attr.grammar]):
// leading attributes on alias-declarations and using-enum-declarations are
// dropped without semantic attribute checks while preserving parse-time checks;
// non-alias using-declarations and using-directives still check their attrs.
__attribute__((aligned(3))) using NA1 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(-1))) using NA2 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(1.5))) using NA3 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((address_space(-1))) using NA4 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((unused, aligned(3))) using NA5 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((unused(1))) using NA6 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((deprecated(123))) using NA7 = int; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{an attribute list cannot appear here}}
__attribute__((section(1))) using NA8 = int; // expected-error {{expected string literal as argument of 'section' attribute}} expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(bogus_id))) using NA9 = int; // expected-error {{use of undeclared identifier 'bogus_id'}} expected-error {{an attribute list cannot appear here}}
[[gnu::aligned(3)]] using NA10 = int; // expected-error {{an attribute list cannot appear here}}
alignas(3) using NA11 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(3))) [[gnu::aligned(3)]] using NA12 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(3))) using N::x; // expected-error {{requested alignment is not a power of 2}}
__attribute__((aligned(3))) using namespace N; // expected-error {{requested alignment is not a power of 2}}
__attribute__((aligned(3))) using enum E;
__attribute__((deprecated(123))) using enum E; // expected-error {{expected string literal as argument of 'deprecated' attribute}}
[[gnu::aligned(3)]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}

void block_alias() {
  __attribute__((aligned(3))) using BA1 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__((address_space(-1))) using BA2 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__((deprecated(123))) using BA3 = int; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{an attribute list cannot appear here}}
  [[gnu::aligned(3)]] using BA4 = int; // expected-error {{an attribute list cannot appear here}}
  alignas(3) using BA5 = int; // expected-error {{an attribute list cannot appear here}}
  BA1 b1 = 0;
  BA2 b2 = 0;
  (void)b1;
  (void)b2;
}

// Class scope: leading GNU attributes before member `using` fall through to
// member-declaration parsing, matching clang 19 and clang 22.
struct S {
  template<class T> __attribute__((unused)) using MT = T; // expected-error {{expected member name or ';' after declaration specifiers}}
};
S::MT<int> sm; // expected-error {{no template named 'MT' in 'S'}}

template<class U>
struct TS {
  template<class T> __attribute__((unused)) using MT = T; // expected-error {{expected member name or ';' after declaration specifiers}}
};
TS<int>::MT<double> tsm; // expected-error {{no template named 'MT' in 'TS<int>'}}

struct D : B {
  template<class T> __attribute__((unused)) using B::m; // expected-error {{expected member name or ';' after declaration specifiers}}
  template<class T> __attribute__((unused)) using namespace N; // expected-error {{expected member name or ';' after declaration specifiers}}
  template<class T> __attribute__((unused)) using enum E; // expected-error {{expected member name or ';' after declaration specifiers}}
};

// Non-`using` templated declarations with leading GNU attributes do not regress.
template<class T> __attribute__((unused)) void f(T) {}
template<class T> __attribute__((unused)) int v = 0;
template<class T> struct __attribute__((unused)) C {};

void use_non_using() {
  f(1);
  (void)v<int>;
  C<int> c;
  (void)c;
}
