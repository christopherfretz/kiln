#include "prelude.h"
template <class T> struct HX { static constexpr bool value = noexcept(W<T>()); };
// s1: alias, direct static member read
template <class T> using A1 = IC<bool, HX<T>::value>;
static_assert(A1<int>::value && !A1<long>::value);
// s2: conversion function
template <class T> struct Cv { constexpr operator bool() const { return noexcept(W<T>()); } };
template <class T, bool V = Cv<T>{}> struct S2 : IC<bool, V> {};
static_assert(S2<int>::value && !S2<long>::value);
// s3: constructor
template <class T> struct Ct { bool b; constexpr Ct() : b(noexcept(W<T>())) {} };
template <class T, bool V = Ct<T>().b> struct S3 : IC<bool, V> {};
static_assert(S3<int>::value && !S3<long>::value);
// s4: operator call
template <class T> struct Op { constexpr bool operator!() const { return !noexcept(W<T>()); } };
template <class T, bool V = !Op<T>{}> struct S4 : IC<bool, V> {};
static_assert(!S4<int>::value && S4<long>::value);
// s5: default member initializer
template <class T> struct Dm { bool b = noexcept(W<T>()); };
template <class T, bool V = Dm<T>{}.b> struct S5 : IC<bool, V> {};
static_assert(S5<int>::value && !S5<long>::value);
// s6: member typedef of a class (class extent)
template <class T> struct Mt { using type = IC<bool, noexcept(W<T>())>; };
template <class T, bool V = Mt<T>::type::value> struct S6 : IC<bool, V> {};
static_assert(S6<int>::value && !S6<long>::value);
// s7: base clause of another class
template <class T> struct Bc : IC<bool, noexcept(W<T>())> {};
template <class T, bool V = Bc<T>::value> struct S7 : IC<bool, V> {};
static_assert(S7<int>::value && !S7<long>::value);
// s8: array bound in a member declaration
template <class T> struct Ab { char a[noexcept(W<T>()) ? 1 : 2]; };
template <class T, bool V = sizeof(Ab<T>) == 1> struct S8 : IC<bool, V> {};
static_assert(S8<int>::value && !S8<long>::value);
// s9: enumerator of a member enum
template <class T> struct En { enum { v = noexcept(W<T>()) }; };
template <class T, bool V = En<T>::v> struct S9 : IC<bool, V> {};
static_assert(S9<int>::value && !S9<long>::value);
// s10: variable template declared type
template <class T> constexpr IC<bool, noexcept(W<T>())> vt{};
template <class T, bool V = decltype(vt<T>)::value> struct S10 : IC<bool, V> {};
static_assert(S10<int>::value && !S10<long>::value);
// s11: primary chosen after a failed partial, read through member typedef
template <bool B, class T> struct EI {}; template <class T> struct EI<true, T> { using type = T; };
template <class T, class = void> struct Prov { using sel = long; };
template <class T> struct Prov<T, typename EI<noexcept(W<T>()), void>::type> { using sel = char; };
template <class T, bool V = sizeof(typename Prov<T>::sel) == 1> struct S11 : IC<bool, V> {};
static_assert(S11<int>::value && !S11<long>::value);
