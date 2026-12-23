// [class.compare.secondary]/2: whether the result of `<=>` compares with 0 is
// asked at the first use of a defaulted `<`, `<=`, `>` or `>=`, so a return
// type deduced, completed, or given its comparison operators after the class
// is usable, and so is every result that converts to `bool` in the end
// (WP-5610).
//@ expect: run
//@ std: c++23
//@ exit: 7
//@ strict-diags
#include "../cmp.categories/Inputs/compare.h"
template <class T> concept all = requires(const T& a) { a < a; a <= a; a > a; a >= a; };
template <class T> constexpr int bits(const T& a, const T& b) {
  if constexpr (all<T>) return (a < b) * 8 + (a <= b) * 4 + (a > b) * 2 + (a >= b);
  else return 100;
}
#define DEFAULTS_AS(CE, N)                                                     \
  CE bool operator<(const N&) const = default;                                 \
  CE bool operator<=(const N&) const = default;                                \
  friend CE bool operator>(const N&, const N&) = default;                      \
  friend CE bool operator>=(const N&, const N&) = default;
#define DEFAULTS(N) DEFAULTS_AS(constexpr, N)

// The return type is deduced from a body that is a complete-class context.
struct Auto { int v; constexpr auto operator<=>(const Auto& o) const { return v <=> o.v; } DEFAULTS(Auto) };
static_assert(bits(Auto{1}, Auto{2}) == 12 && bits(Auto{2}, Auto{2}) == 5 && bits(Auto{3}, Auto{2}) == 3);
template <class T> struct TAuto {
  T v; friend constexpr auto operator<=>(const TAuto& a, const TAuto& b) { return a.v <=> b.v; } DEFAULTS(TAuto) };
static_assert(bits(TAuto<int>{1}, TAuto<int>{2}) == 12 && bits(TAuto<int>{3}, TAuto<int>{2}) == 3);

// The class returned is completed, and its operators are declared, later.
struct Late; struct After {}; struct L1; struct L2;
Late operator<=>(const L1&, const L1&);
After operator<=>(const L2&, const L2&);
struct L1 { int v; DEFAULTS_AS(inline, L1) };
struct L2 { int v; DEFAULTS_AS(inline, L2) };
struct Late { int d; };
#define WITH_ZERO(N, E)                                                        \
  bool operator<(N r, int) { return E < 0; } bool operator<=(N r, int) { return E <= 0; } \
  bool operator>(N r, int) { return E > 0; } bool operator>=(N r, int) { return E >= 0; }
int last;
WITH_ZERO(Late, r.d)
WITH_ZERO(After, (static_cast<void>(r), last))
Late operator<=>(const L1& a, const L1& b) { return {a.v - b.v}; }
After operator<=>(const L2& a, const L2& b) { last = a.v - b.v; return {}; }

// Other results: arithmetic, an unscoped enumeration, a class that converts
// to one, and a comparison with 0 whose own result converts to `bool`.
enum E { minus = -1, zero, plus };
struct Conv { int d; constexpr operator int() const { return d; } };
struct Yes { bool b; constexpr operator bool() const { return b; } };
struct Rich { int d; };
constexpr Yes operator<(Rich r, int) { return {r.d < 0}; }
constexpr Yes operator<=(Rich r, int) { return {r.d <= 0}; }
constexpr int operator>(Rich r, int) { return r.d > 0; }
constexpr const bool operator>=(Rich r, int) { return r.d >= 0; }
struct I { int v; friend constexpr int operator<=>(const I& a, const I& b) { return a.v - b.v; } DEFAULTS(I) };
struct D { int v; friend constexpr double operator<=>(const D& a, const D& b) { return a.v - b.v; } DEFAULTS(D) };
struct N { int v; friend constexpr E operator<=>(const N& a, const N& b) { return a.v < b.v ? minus : a.v > b.v ? plus : zero; } DEFAULTS(N) };
struct C { int v; friend constexpr Conv operator<=>(const C& a, const C& b) { return {a.v - b.v}; } DEFAULTS(C) };
struct R { int v; constexpr Rich operator<=>(const R& b) const { return {v - b.v}; } DEFAULTS(R) };
template <class T> constexpr bool ordered() {
  return bits(T{1}, T{2}) == 12 && bits(T{2}, T{2}) == 5 && bits(T{3}, T{2}) == 3;
}
static_assert(ordered<I>() && ordered<D>() && ordered<N>() && ordered<C>() && ordered<R>());

// Only the operator each default needs has to be usable.
struct Half {}; bool operator<(Half, int);
struct H { Half operator<=>(const H&) const; bool operator<(const H&) const = default; bool operator>(const H&) const = default; };
template <class T> concept lt = requires(const T& a) { a < a; };
template <class T> concept gt = requires(const T& a) { a > a; };
static_assert(lt<H> && !gt<H>);

int main() {
  if (!ordered<L1>()) return 1;
  if (!ordered<L2>()) return 2;
  return 7;
}
