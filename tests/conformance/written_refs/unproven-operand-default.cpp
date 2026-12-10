// Unevaluated operands in default template arguments: noexcept, sizeof
// of a class template specialization, a trait outside the pure list and
// a requires-expression each charge the DefaultArg key (WP-5018).
// [temp.param]/10, [expr.unary.noexcept], [expr.sizeof], [meta.rel],
// [expr.prim.req].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-default.refs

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
template <class T, bool B = noexcept(W<T>())> struct N : IC<bool, B> {};
template <class T, unsigned Z = sizeof(Box<T>)> struct S : IC<unsigned, Z> {};
template <class T, bool B = __is_base_of(Base, Box<T>)> struct Tr : IC<bool, B> {};
template <class T, bool B = requires(T t) { t.v; }> struct Rq : IC<bool, B> {};
template <class T> struct Derived : N<T> {};
static_assert(N<Yes>::value && !N<No>::value);
static_assert(S<Yes>::value == sizeof(int) && S<No>::value == 1);
static_assert(Tr<Yes>::value && !Tr<No>::value);
static_assert(Rq<Yes>::value && !Rq<No>::value);
static_assert(Derived<Yes>::value && !Derived<No>::value);
