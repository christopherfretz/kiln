// [class.spaceship]/2, [class.compare.default]/1: the `<=>`, or the `<`
// and `==` of a synthesized three-way comparison, that a class template's
// defaulted `<=>` uses are found by unqualified lookup at the `= default`
// too (WP-5557).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"

// A deduced return type.
namespace b01 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; };
static_assert((L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50) == 7);
}

// A member that is not dependent.
namespace b06 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { e::E m; std::strong_ordering operator<=>(const L&) const = default; };
static_assert((L<int>{{1}} < L<int>{{2}} ? 7 : 50) == 7);
}

// The friend form and its implicit `==`.
namespace b03 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; friend auto operator<=>(const L&, const L&) = default; };
static_assert((L<e::E>{{1}} < L<e::E>{{2}} && L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50) == 7);
}

// Synthesized from `<` and `==`.
namespace b04 {
namespace e { struct E { int v; }; }
constexpr bool operator<(e::E a, e::E b) { return a.v < b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; std::weak_ordering operator<=>(const L&) const = default; };
static_assert((L<e::E>{{1}} < L<e::E>{{2}} && L<e::E>{{2}} > L<e::E>{{1}} ? 7 : 50) == 7);
}

// Synthesized, friend form.
namespace b05 {
namespace e { struct E { int v; }; }
constexpr bool operator<(e::E a, e::E b) { return a.v < b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { e::E m; friend std::weak_ordering operator<=>(const L&, const L&) = default; };
static_assert((L<int>{{1}} < L<int>{{2}} && L<int>{{1}} == L<int>{{1}} ? 7 : 50) == 7);
}
