// [temp.dep.expr]/3, [temp.dep.candidate], [temp.res.general] (WP-3880): a
// new-expression deducing a class template placeholder from a
// type-dependent initializer is type-dependent, so a call taking it is
// dependent and resolved at instantiation: `pick(H2<int> *)`, declared
// before the template or (found by argument-dependent lookup, H2 being
// global) after it, is a better match than `pick(const void *)`. Binding
// the call in the definition picked the `const void *` overload.
// Found by a tooling client.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};
long pick(const void *);
int pick(H2<int> *);
template <class T> auto f(T t) { return pick(new H2(t)); }
template <class T> auto f_list(T t) { return pick(new H2{t}); }
template <class T> auto g(T t) { return late(new H2(t)); }
template <class T> auto g_list(T t) { return late(new H2{t}); }
long late(const void *);
int late(H2<int> *);
static_assert(__is_same(decltype(f(1)), int));
static_assert(__is_same(decltype(f_list(1)), int));
static_assert(__is_same(decltype(g(1)), int));
static_assert(__is_same(decltype(g_list(1)), int));
static_assert(__is_same(decltype(f(1L)), long));
