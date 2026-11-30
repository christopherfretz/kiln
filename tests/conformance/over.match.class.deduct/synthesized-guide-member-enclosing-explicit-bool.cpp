// [over.match.class.deduct]/1, [dcl.fct.spec]/3 (WP-3794):
// CTAD for a member class template of a class template specialization
// substitutes the enclosing class template's arguments into a constructor's
// `explicit(bool)` specifier; when `explicit(sizeof(T) > 1)` evaluates to
// `false` (for `T = char`), the synthesized implicit guide is non-explicit
// and copy-initialization succeeds.
// Clang 19 and 22 reject `O<char>::I a = 1;` (GCC accepts).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(clang): clang 19/22 reject copy-init CTAD for a member class template whose explicit(bool) depends only on the enclosing template parameter
template <class T, class U> inline constexpr bool is_same_v = false;
template <class T> inline constexpr bool is_same_v<T, T> = true;

template <class T> struct O {
  template <class V> struct I {
    explicit(sizeof(T) > 1) I(V);
  };
};

O<char>::I a = 1;
static_assert(is_same_v<decltype(a), O<char>::I<int>>);
O<int>::I d(1);
static_assert(is_same_v<decltype(d), O<int>::I<int>>);
