// [over.match.class.deduct]/1, [dcl.fct.spec]/3 (WP-3794):
// each notional constructor (implicit deduction guide) of a constructor
// template has that constructor template's explicit-specifier re-indexed into
// the guide's template parameters. With `A` deduced empty,
// `explicit(sizeof...(A) == 0)` evaluates to `true`, so copy-initialization
// drops that guide and selects `HP(T) -> HP<T>`, deducing `HP<W<int>>`.
// Clang 19 and 22 differ here: they fail to re-index the explicit-specifier
// into the guide's parameters, deduce `HP<int>`, and reject copy-init.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(clang): clang 19/22 fail to re-index explicit(sizeof...(A) == 0) into the implicit guide and deduce HP<int>
template <class T, class U> inline constexpr bool is_same_v = false;
template <class T> inline constexpr bool is_same_v<T, T> = true;

template <class T> struct W { T t; };
template <class T> struct HP {
  HP(T);
  template <class... A> explicit(sizeof...(A) == 0) HP(W<T>, A...);
};

HP v = W<int>{};
static_assert(is_same_v<decltype(v), HP<W<int>>>);
