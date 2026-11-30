// [basic.lookup.argdep]/2, [over.match.oper]/3.2 (WP-3789): operator lookup in
// a template specialization considers the unconverted operand types, so a
// non-member operator found only through a derived class's namespace is
// selected even when a base-class operator exists in the enclosing namespace or
// the selected operator itself takes the base class by value.
//@ std: c++20
//@ expect: run
#include <type_traits>

struct B {
  int v;
};
bool operator==(B, B) { return true; }

namespace n1 {
struct D1 : B {};
int operator==(const D1 &, const D1 &) { return 42; }
} // namespace n1

namespace n2 {
struct D2 : B {};
int operator+(B, B) { return 17; }
int operator-(B) { return 23; }
B &operator+=(B &a, B y) {
  a.v += y.v;
  return a;
}
} // namespace n2

namespace n3 {
struct D3 : B {};
bool operator==(const D3 &, const D3 &) { return false; }
} // namespace n3

template <class T> auto pe(T x) { return x == x; }
template <class T> auto pa(T x) { return x + x; }
template <class T> auto pn(T x) { return -x; }
template <class T> auto paa(B &a, T y) {
  a += y;
  return a.v;
}
template <class T> auto pne(T x) { return x != x; }
template <class... Ts> auto pfold(Ts... xs) { return (xs + ...); }

int main() {
  auto r1 = pe(n1::D1{1});
  static_assert(std::is_same_v<decltype(r1), int>);
  if (r1 != 42) return 1;

  n2::D2 d2{5};
  auto r2 = pa(d2);
  static_assert(std::is_same_v<decltype(r2), int>);
  if (r2 != 17) return 2;

  auto r3 = pn(d2);
  if (r3 != 23) return 3;

  B acc{10};
  if (paa(acc, d2) != 15) return 4;

  // `!=` rewritten via `n3::operator==(const D3 &, const D3 &)` (found only
  // via `n3`, returning `false`), yielding `true` rather than `false` from
  // `::operator==(B, B)`.
  if (pne(n3::D3{1}) != true) return 5;

  if (pfold(d2, d2) != 17) return 6;

  return 0;
}
