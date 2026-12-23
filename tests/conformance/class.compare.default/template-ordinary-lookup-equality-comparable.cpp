// [class.compare.default]/1, [concept.equalitycomparable]: a class
// template whose defaulted `==` uses an operator only unqualified lookup
// finds is equality comparable (WP-5557); one whose operator is declared
// after the template is not.
//@ expect: compile-ok
//@ std: c++20
#include <concepts>
namespace e { struct E { int v; }; struct F { int v; }; }
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> struct Fixed { e::E m; bool operator==(const Fixed&) const = default; };
template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::F, e::F) { return true; }
static_assert(std::equality_comparable<Fixed<int>>);
static_assert(std::equality_comparable<L<int>>);
static_assert(std::equality_comparable<L<e::E>>);
static_assert(!std::equality_comparable<L<e::F>>);
