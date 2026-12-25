// Unevaluated operands in atomic constraints: unproved `noexcept` and `sizeof`
// of a class template specialization each charge the Satisfaction key
// (WP-5018); `Tr` lists the class it asks about (WP-5834). A requires-expression without a
// missed read — including a compound `noexcept` requirement whose operand is
// proved (`Rq`, WP-5099) — stays complete. [temp.constr.atomic],
// [expr.unary.noexcept], [expr.sizeof], [meta.rel], [expr.prim.req.compound].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-sat.refs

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
template <class T> concept N = noexcept(W<T>());
template <class T> concept S = sizeof(Box<T>) == sizeof(int);
template <class T> concept Tr = __is_base_of(Base, Box<T>);
template <class T> concept Rq = requires(T t) { { probe(t) } noexcept; };
template <class T> concept Plain = requires(T t) { t.v; };
static_assert(N<Yes> && !N<No>);
static_assert(S<Yes> && !S<No>);
static_assert(Tr<Yes> && !Tr<No>);
static_assert(Rq<Yes> && !Rq<No>);
static_assert(Plain<Yes> && !Plain<No>);
