// Unevaluated operands in an alias template's type-id: noexcept, sizeof
// of a class template specialization, a trait outside the pure list and
// a requires-expression each charge the Alias key (WP-5018).
// [temp.alias]/2, [expr.unary.noexcept], [expr.sizeof], [meta.rel],
// [expr.prim.req].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-alias.refs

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
template <class T> using N = IC<bool, noexcept(W<T>())>;
template <class T> using S = IC<unsigned, sizeof(Box<T>)>;
template <class T> using Tr = IC<bool, __is_base_of(Base, Box<T>)>;
template <class T> using Rq = IC<bool, requires(T t) { t.v; }>;
static_assert(N<Yes>::value && !N<No>::value);
static_assert(S<Yes>::value == sizeof(int) && S<No>::value == 1);
static_assert(Tr<Yes>::value && !Tr<No>::value);
static_assert(Rq<Yes>::value && !Rq<No>::value);
