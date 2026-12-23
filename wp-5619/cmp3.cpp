#include <compare>
struct A { int x; constexpr auto operator<=>(const A &) const = default; };
constexpr bool n = noexcept(A{1} <=> A{2});      // the exception specification first
static_assert((A{1} <=> A{2}) < 0);              // then the definition
struct B { int x[2]; bool operator==(const B &) const = default; };
constexpr bool m = noexcept(B{} == B{});         // an array member: a loop variable
