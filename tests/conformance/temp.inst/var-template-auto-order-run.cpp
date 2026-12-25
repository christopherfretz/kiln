//@ expect: run
//@ std: c++20
//@ stdout: 1 1 1 1 1 1
//@ skip(clang): the order is unspecified; clang 19/22 print 0 0 0 0 0 0
// WP-6511: pins the order of today, not a decision. A `const auto`
// specialization reads an `auto` one ([basic.start.dynamic]/1: unordered).
// clang 19/22 start the reader first, each of the six reads 0. kiln starts the
// other one at its first naming, too early, so each reads 1, as with
// g++ 14 and 16.1. A change of the order turns these values.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <int I> inline auto a = e(1);
template <int I> auto b = e(1);
template <int I> [[gnu::used]] inline auto c = e(1);
template <int I> inline const auto ra = a<I>;
template <int I> inline const auto rb = b<I>;
template <int I> inline const auto rc = c<I>;

// The reader is named before, only for its type.
using Na = decltype(ra<1>);
using Nb = decltype(rb<1>);
using Nc = decltype(rc<1>);
int named_a() { return ra<1>; }
int named_b() { return rb<1>; }
int named_c() { return rc<1>; }

// The reader is named by an instantiation at the end of the unit.
template <int I> int in_a() { return ra<I>; }
template <int I> int in_b() { return rb<I>; }
template <int I> int in_c() { return rc<I>; }
int templ_a() { return in_a<2>(); }
int templ_b() { return in_b<2>(); }
int templ_c() { return in_c<2>(); }

int main() {
  printf("%d %d %d ", named_a(), named_b(), named_c());
  printf("%d %d %d\n", templ_a(), templ_b(), templ_c());
}
