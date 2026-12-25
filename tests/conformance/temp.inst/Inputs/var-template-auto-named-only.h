#pragma once
// WP-6004: the first half of a unit; the second half is
// var-template-auto-named-only-check.h.
#ifndef EXPORT
#define EXPORT
#endif
EXPORT inline int started[8];
EXPORT inline int e(int i) { return ++started[i], i; }
EXPORT template <int I> auto plain = e(I);
EXPORT template <int I> inline auto inl = e(I);
EXPORT template <int I> const auto constant = e(I);
EXPORT template <int I> inline const auto &ref = e(I);
EXPORT template <int I> [[gnu::used]] inline auto kept = e(I);
EXPORT struct M { template <int I> static inline auto in = e(I); };
// `<1>` is only named here and used by the includer, `<2>` the reverse,
// `<3>` is only named here, `<4>` only in the includer, `<5>` is used on both
// sides, `<6>` only here and `<7>` only in the includer.
#define USE(I) (plain<I> + inl<I> + constant<I> + ref<I> + kept<I> + M::in<I>)
EXPORT using N1 = decltype USE(1);
EXPORT using N3 = decltype USE(3);
EXPORT inline int u2() { return USE(2); }
EXPORT inline int u5() { return USE(5); }
EXPORT inline int u6() { return USE(6); }
