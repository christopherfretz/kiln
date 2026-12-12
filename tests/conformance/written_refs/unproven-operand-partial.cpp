// Unevaluated operands in a partial specialization's arguments:
// noexcept, sizeof of a class template specialization, a trait outside
// the pure list and a requires-expression each charge the PartialMatch
// key (WP-5018). [temp.spec.partial.match], [expr.unary.noexcept],
// [expr.sizeof], [meta.rel], [expr.prim.req].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-partial.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
struct Base {};
struct Yes : Base { int v; };
struct No {};
void probe(Yes) noexcept;
void probe(No);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <class T> struct Box : T {};
template <bool> struct En {};
template <> struct En<true> { using type = void; };
template <class T, class = void> struct N : IC<bool, false> {};
template <class T> struct N<T, typename En<noexcept(W<T>())>::type> : IC<bool, true> {};
template <class T, class = void> struct S : IC<bool, false> {};
template <class T> struct S<T, typename En<sizeof(Box<T>) == sizeof(int)>::type> : IC<bool, true> {};
template <class T, class = void> struct Tr : IC<bool, false> {};
template <class T> struct Tr<T, typename En<__is_base_of(Base, Box<T>)>::type> : IC<bool, true> {};
template <class T, class = void> struct Rq : IC<bool, false> {};
template <class T> struct Rq<T, typename En<requires(T t) { t.v; }>::type> : IC<bool, true> {};
static_assert(N<Yes>::value && !N<No>::value);
static_assert(S<Yes>::value && !S<No>::value);
static_assert(Tr<Yes>::value && !Tr<No>::value);
static_assert(Rq<Yes>::value && !Rq<No>::value);
