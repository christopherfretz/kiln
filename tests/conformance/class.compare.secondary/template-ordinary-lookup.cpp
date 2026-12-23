// [class.compare.secondary]/2: a class template's defaulted secondary
// comparison beside a defaulted `<=>` whose member operators only
// unqualified lookup finds (WP-5557).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"

// `!=`.
namespace c01 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator!=(const L&) const = default; };
static_assert((L<e::E>{{1}} != L<e::E>{{2}} ? 7 : 50) == 7);
}

// `<`.
namespace c02 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator<(const L&) const = default; };
static_assert((L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50) == 7);
}

// `<=`.
namespace c03 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator<=(const L&) const = default; };
static_assert((L<e::E>{{1}} <= L<e::E>{{2}} ? 7 : 50) == 7);
}

// `>`.
namespace c04 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator>(const L&) const = default; };
static_assert((L<e::E>{{2}} > L<e::E>{{1}} ? 7 : 50) == 7);
}

// `>=`.
namespace c05 {
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator>=(const L&) const = default; };
static_assert((L<e::E>{{2}} >= L<e::E>{{1}} ? 7 : 50) == 7);
}
