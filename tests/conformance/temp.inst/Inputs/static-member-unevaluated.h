#pragma once
// WP-6004: the first half of a unit; the second half is
// static-member-unevaluated-check.h.
inline int started[16];
inline int e(int i) { return ++started[i], i; }
inline int reg(const volatile void *) { return 1; }
struct D {
  int i;
  D(int i) : i(e(i)) {}
  ~D() {}
};
template <int I, class T = int> struct S {
  static inline const int i = e(I);
  static inline const auto a = e(I);
  static inline const D &r = D(I);
  static inline const auto t = T(e(I));
};
template <class> struct M { template <int I> static inline const int t = e(I); };
#define ALL(I) S<I>::i, S<I>::a, S<I>::r, S<I>::t, M<int>::t<I>
template <int I> int size() { return sizeof((ALL(I), 0)); }
template <int I> int type() { return decltype((ALL(I), 0))(); }
template <int I> int no_except() { return noexcept(ALL(I)); }
template <int I> int req() { return requires { (ALL(I)); }; }
template <int I> int specifier() noexcept(noexcept(ALL(I))) { return 0; }
template <int I> auto ret() -> decltype((ALL(I), 0)) { return 0; }
template <int I> requires requires { (ALL(I)); } int constraint() { return 0; }
template <int I> concept C = requires { (ALL(I)); };
template <int I> requires C<I> int by_concept() { return 0; }
template <int I> inline auto init = sizeof((ALL(I), 0));
inline int named() {
  return size<1>() + type<2>() + no_except<3>() + req<4>() + specifier<5>() + ret<6>() +
         constraint<7>() + by_concept<8>() + int(init<9>);
}
// Named in an evaluated operand, too: by a function, or by the initializer of a
// variable that is only named itself.
#define USE(I) reg(&S<I>::i) + reg(&S<I>::a) + reg(&S<I>::r) + reg(&S<I>::t) + reg(&M<int>::t<I>)
template <int I> int uses() { return USE(I); }
inline int used() { return uses<10>() + size<11>() + uses<11>(); }
template <int I> inline auto direct = USE(I);
inline int sized() { return size<12>(); }
using N = decltype(direct<12>);
