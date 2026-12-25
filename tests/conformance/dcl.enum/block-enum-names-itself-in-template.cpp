// [basic.scope.pdecl], [temp.inst]/3: a block-scope enumeration of a function
// template or generic lambda is one type: named in its own enumerator list
// and after it. `W<M, N>` named in the list hands its `M` to the friend
// `get(Tag<N>)`, which the function reads after the enumeration. WP-5944.
//@ std: c++23
//@ expect: compile-ok
template <int I> struct Tag { friend constexpr auto get(Tag); };
template <class E, int I> struct W {
  friend constexpr auto get(Tag<I>) { return (E *)nullptr; }
  static constexpr int v = 7;
};
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;
template <class E> constexpr const char *name() { return __PRETTY_FUNCTION__; }
constexpr int length(const char *p) { int n = 0; while (p[n]) ++n; return n; }

template <int N> constexpr bool unscoped() {
  enum M { X = 1, Y = W<M, N>::v };
  return Y == 7 && same<M *, decltype(get(Tag<N>()))>;
}
template <int N> constexpr bool fixed() {
  enum M : int { X = 1, Y = W<M, N>::v, Z = length(name<M>()) };
  return Y == 7 && same<M *, decltype(get(Tag<N>()))> && Z == length(name<M>());
}
template <int N> constexpr bool scoped() {
  enum class M { X = 1, Y = W<M, N>::v, Z = length(name<M>()) };
  return int(M::Y) == 7 && same<M *, decltype(get(Tag<N>()))> && int(M::Z) == length(name<M>());
}
template <int N> constexpr bool two_blocks() {
  { enum M : int { X = 1, Y = W<M, N>::v }; if (!same<M *, decltype(get(Tag<N>()))>) return false; }
  enum M : int { X = 1, Y = W<M, N + 1>::v };
  return same<M *, decltype(get(Tag<N + 1>()))>;
}
constexpr auto lambda = [](auto t) {
  enum M : int { X = 1, Y = W<M, decltype(t)::n>::v };
  return same<M *, decltype(get(Tag<decltype(t)::n>()))>;
};
template <int N> struct C { static constexpr int n = N; };
static_assert(unscoped<0>());
static_assert(fixed<1>());
static_assert(scoped<2>());
static_assert(two_blocks<3>());
static_assert(lambda(C<5>()));
