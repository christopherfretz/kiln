// [class.compare.default]/4, [class.eq]/2: the implicit `==` of a class
// template's defaulted `<=>`, and `!=` rewritten from a defaulted `==`,
// use the operators unqualified lookup finds at the `= default` (WP-5557).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"

// The implicit `==`.
namespace b02 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; };
static_assert((L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50) == 7);
}

// `!=` rewritten from `==`.
namespace a07 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
static_assert((L<e::E>{} != L<e::E>{} ? 50 : 7) == 7);
}
