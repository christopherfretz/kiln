#include <compare>
struct A { int x; auto operator<=>(const A &) const = default; };                         // 2: only in decltype
using T1 = decltype(A{} <=> A{});
struct B { int x, y; constexpr auto operator<=>(const B &) const = default; };            // 4: evaluated, then used
static_assert((B{1, 2} <=> B{1, 3}) < 0);
struct C { int x; constexpr std::strong_ordering operator<=>(const C &) const = default; }; // 6: declared type, evaluated
static_assert((C{1} <=> C{2}) < 0);
struct D { int x; constexpr std::strong_ordering operator<=>(const D &) const = default; }; // 8: used only
bool f(D a, D b) { return a < b; }
struct E { int x; constexpr auto operator<=>(const E &) const = default; };               // 10: never used
struct F { int x; auto operator<=>(const F &) const = default; };                         // 11: used only
bool g(F a, F b) { return a < b; }
