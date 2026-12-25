// [temp.constr.decl]/3, [temp.constr.atomic]/3: a constrained generic lambda
// in the declarator of another generic lambda in a template. When `T` is
// substituted, the outer lambda's own parameter `X` is still to come; the
// inner constraint is checked with the arguments of all three levels when the
// outer operator is instantiated. kiln checked it without `X`'s level and
// stopped with "still value-dependent after substitution" (WP-5697).
//@ std: c++20
struct S {
  int size;
};
struct N {};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <int N> struct Z {
  char c[N];
  using next = Z<N + 1>;
};
template <class P> concept Has = requires(P p) { p->size; };

template <int N> struct Size {
  char c[N];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

// The exception specification, in an alias, a variable and a class template.
template <class T> using Al = decltype([]<class X>(X *) noexcept(sizeof([](auto *q) requires Has<decltype(q)> { return 1; }((X *)nullptr)) != 0) { return 0; }((T *)nullptr));
static_assert(__is_same(Al<S>, int));
template <class T> constexpr bool ex = noexcept([]<class X>(X *) noexcept(sizeof([](auto *q) requires Has<decltype(q)> { return R1(); }((X *)nullptr)) == 10) { return 0; }((T *)nullptr));
static_assert(ex<S>);
template <class T> struct Member {
  int n = []<class X>(X *) noexcept(sizeof([](auto *q) requires Has<decltype(q)> { return 1; }((X *)nullptr)) != 0) { return 7; }((T *)nullptr);
};
static_assert(Member<S>().n == 7);

// The trailing return type, a default argument, the body, a requires-clause.
template <class T> constexpr int trailing = sizeof([]<class X>(X *) -> Size<sizeof([](auto *q) requires Has<decltype(q)> { return R1(); }((X *)nullptr))> { return {}; }((T *)nullptr));
static_assert(trailing<S> == 10);
template <class T> constexpr int arg = []<class X>(X *, int i = sizeof([](auto *q) requires Has<decltype(q)> { return R1(); }((X *)nullptr))) { return i; }((T *)nullptr);
static_assert(arg<S> == 10);
template <class T> constexpr int body = []<class X>(X *) { return sizeof([](auto *q) requires Has<decltype(q)> { return R1(); }((X *)nullptr)); }((T *)nullptr);
static_assert(body<S> == 10);
template <class T> constexpr int clause = []<class X>(X *) requires(sizeof([](auto *q) requires Has<decltype(q)> { return R1(); }((X *)nullptr)) == 10) { return 7; }((T *)nullptr);
static_assert(clause<S> == 7);

// A false constraint leaves the other overload.
template <class T> constexpr int chosen = sizeof([]<class X>(X *) -> Size<sizeof(Over{[](auto *q) requires Has<decltype(q)> { return R1(); }, [](const void *) { return R2(); }}((X *)nullptr))> { return {}; }((T *)nullptr));
static_assert(chosen<S> == 10);
static_assert(chosen<N> == 20);

// Each level reads its own argument: T is Z<1>, X is Z<2>, Q is Z<3>.
template <class A, class B, class C, int a, int b, int c> concept Is = sizeof(A) == a && sizeof(B) == b && sizeof(C) == c;
template <class T> constexpr int level_arg = []<class X>(X *, int i = sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr))) { return i; }((typename T::next *)nullptr);
static_assert(level_arg<Z<1>> == 10);
template <class T> constexpr int level_body = []<class X>(X *) { return sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr)); }((typename T::next *)nullptr);
static_assert(level_body<Z<1>> == 10);
template <class T> constexpr int level_clause = []<class X>(X *) requires(sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr)) == 10) { return 7; }((typename T::next *)nullptr);
static_assert(level_clause<Z<1>> == 7);
