//@ std: c++23
//@ args: -fkiln-dump-written-ref-spellings
//@ written-refs: subst-spelling-paths.refs

// The recording paths of spelling records (WP-5118, spec/ast.md §18.14.13),
// each with a key this golden pins (reduced from real code): NttpType keys
// of a class template-id and of a function template's explicit arguments
// (written, and formed in an instantiation); a Deduction key's fallback;
// defaults completing a deduction (a template template parameter's
// template-id, an alias's in class template argument deduction);
// satisfaction with deduced arguments (a function template, a partial
// specialization, a type-constraint) and with a specialization's (a
// member); a partial mapping's failed slot, with a non-type parameter's
// type and its default after the hole (`CN`) and a default before it
// (`CD`); and the BaseClause, VarInit and ConstexprBody fallback.
template<class T> T mk();
namespace n { struct X { using type = int; static constexpr bool ok = true; }; char g(X); }
namespace m { struct Y {}; }

template<class T, decltype(g(mk<T>())) N> struct S { static constexpr int v = N; };
static_assert(S<n::X, 3>::v == 3);
template<class T, decltype(g(mk<T>())) N> constexpr int fn() { return N; }
static_assert(fn<n::X, 5>() == 5);
template<class T, decltype(g(mk<T>())) N> constexpr int fi() { return N; }
template<class U> constexpr int gi() { return fi<U, 6>(); }
static_assert(gi<n::X>() == 6);

template<class T, class = decltype(g(mk<T>()))> constexpr bool r(int) { return true; }
template<class T> constexpr bool r(...) { return false; }
static_assert(!r<m::Y>(0));

template<class T, class U = decltype(g(mk<T>()))> struct B3 {};
template<template<class> class U, class T> constexpr int tt(U<T>) { return 1; }
static_assert(tt(B3<n::X, char>{}) == 1);
template<class T> struct G3 { G3(T) {} };
template<class T, class = decltype(g(mk<T>()))> using GA = G3<T>;
GA ga{n::X{}};

template<class T> concept HasType = requires { typename T::type; };
template<class T> requires HasType<T> typename T::type k(T);
using K = decltype(k(n::X{}));
template<class T> struct P { static constexpr int v = 0; };
template<class T> requires HasType<T> struct P<T *> { static constexpr int v = 1; };
static_assert(P<n::X *>::v == 1);
constexpr int tc(HasType auto) { return 1; }
static_assert(tc(n::X{}) == 1);
template<class T> struct M { constexpr int mf() requires (T::ok) { return 1; } };
static_assert(M<n::X>{}.mf() == 1);

template<class T, class U> concept CP2 = sizeof(g(mk<T>())) == 1 || sizeof(U) == 0;
template<class T> concept Mapped = CP2<T, typename T::missing>;
static_assert(Mapped<n::X>);
template<class T, class U, decltype(g(mk<T>())) N = 1>
concept CN = sizeof(g(mk<T>())) == N || sizeof(U) == 0;
template<class T> concept MappedN = CN<T, typename T::missing>;
static_assert(MappedN<n::X>);
template<class T, decltype(g(mk<T>())) N = 1, class U = typename T::missing>
concept CD = sizeof(g(mk<T>())) == N || sizeof(U) == 0;
template<class T> concept MappedD = CD<T>;
static_assert(MappedD<n::X>);

template<class T, T V> struct IC { static constexpr T value = V; };
template<class T, T> struct SameType;
template<class T> struct Fmt;
template<> struct Fmt<int> { static void format(const int &); };
template<class T> struct HasFmt {
  typedef void (*Sig)(const T &);
  template<class U> static char test(SameType<Sig, &U::format> *);
  template<class U> static double test(...);
  static const bool value = sizeof(test<Fmt<T>>(0)) == 1;
};
template<class T> struct UsesFmt : IC<bool, HasFmt<T>::value> {};
static_assert(UsesFmt<int>::value);
