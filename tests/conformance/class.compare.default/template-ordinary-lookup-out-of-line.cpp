// [class.compare.default]/1: a member comparison of a class template
// defaulted outside its class uses the operators unqualified lookup finds
// at that `= default`, as GCC does (WP-5557, docs/status/deviations.md).
// clang 19 and 22 do only argument-dependent lookup there, though not for
// a comparison defaulted in its class: their answer is beside each row.
// An explicit specialization of the member is one such form: its lookup is
// its own when the primary's member is not defaulted.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): only argument-dependent lookup is done for the out-of-line form
#include "../cmp.categories/Inputs/compare.h"

// `n::operator==` is better than the global template. clang 19, 22: 7.
namespace j01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <class T> constexpr bool L<T>::operator==(const L&) const = default; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// It is declared between the class and the `= default`. clang 19, 22: 7.
namespace j02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
constexpr bool operator==(const E&, const E&) { return false; }
template <class T> constexpr bool L<T>::operator==(const L&) const = default; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// A member class template. clang 19, 22: 7.
namespace j04 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct S { template <class U> struct L { T m; U u; constexpr bool operator==(const L&) const; }; };
template <class T> template <class U> constexpr bool S<T>::L<U>::operator==(const L&) const = default; }
static_assert((n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50) == 50);
}

// No operator is found by argument-dependent lookup. clang 19, 22:
// rejected, "call to function 'operator==' that is neither visible in the
// template definition nor found by argument-dependent lookup".
namespace j03 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <class T> constexpr bool L<T>::operator==(const L&) const = default;
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// `<=>`. clang 19, 22: rejected, the same for 'operator<=>'.
namespace j05 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; constexpr std::strong_ordering operator<=>(const L&) const; };
template <class T> constexpr std::strong_ordering L<T>::operator<=>(const L&) const = default;
static_assert((L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50) == 7);
}

// An explicit specialization of a member defined otherwise in its class.
// clang 19, 22: 7.
namespace j06 {
namespace e { struct E { int v; }; template <class T> constexpr bool operator==(const T&, const T&) { return true; } }
constexpr bool operator==(const e::E&, const e::E&) { return false; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const { return true; } };
template <> constexpr bool L<e::E>::operator==(const L&) const = default;
static_assert((L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50) == 50);
}

// Of a member that is only declared. clang 19, 22: 7.
namespace j07 {
namespace e { struct E { int v; }; template <class T> constexpr bool operator==(const T&, const T&) { return true; } }
constexpr bool operator==(const e::E&, const e::E&) { return false; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <> constexpr bool L<e::E>::operator==(const L&) const = default;
static_assert((L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50) == 50);
}

// No operator is found by argument-dependent lookup. clang 19, 22:
// rejected, "defaulting this equality comparison operator would delete it
// after its first declaration".
namespace j08 {
namespace e { struct E { int v; }; }
constexpr bool operator==(const e::E&, const e::E&) { return false; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <> constexpr bool L<e::E>::operator==(const L&) const = default;
static_assert((L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50) == 50);
}
