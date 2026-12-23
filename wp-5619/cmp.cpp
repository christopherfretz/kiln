#include <compare>
struct A { int x, y; auto operator<=>(const A &) const = default; };
bool f(A a, A b) { return a < b; }
struct B { int x; std::strong_ordering operator<=>(const B &) const = default; };
bool g(B a, B b) { return a < b; }
