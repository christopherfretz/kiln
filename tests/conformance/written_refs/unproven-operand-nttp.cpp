// Unevaluated operands in a non-type template parameter's type:
// noexcept, sizeof of a class template specialization, a trait outside
// the pure list and a requires-expression each charge the NttpType key
// (WP-5018). [temp.param]/6, [expr.unary.noexcept], [expr.sizeof],
// [meta.rel], [expr.prim.req].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-nttp.refs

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
template <class T, IC<bool, noexcept(W<T>())> V = {}> struct N {
  static constexpr bool value = V.value;
};
template <class T, IC<unsigned, sizeof(Box<T>)> V = {}> struct S {
  static constexpr unsigned value = V.value;
};
template <class T, IC<bool, __is_base_of(Base, Box<T>)> V = {}> struct Tr {
  static constexpr bool value = V.value;
};
template <class T, IC<bool, requires(T t) { t.v; }> V = {}> struct Rq {
  static constexpr bool value = V.value;
};
static_assert(N<Yes>::value && !N<No>::value);
static_assert(S<Yes>::value == sizeof(int) && S<No>::value == 1);
static_assert(Tr<Yes>::value && !Tr<No>::value);
static_assert(Rq<Yes>::value && !Rq<No>::value);
