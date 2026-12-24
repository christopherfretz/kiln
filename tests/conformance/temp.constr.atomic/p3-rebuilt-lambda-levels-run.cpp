// [temp.constr.atomic]/3: each level of nested generic lambdas in a template
// reads its own argument: T is S<1>, X is S<2> and Q is S<3>. kiln read Q's
// argument for X (WP-5697). g++ 14.2 and 16.1 accept every row.
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 read the argument of the wrong level or crash, row by row below
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <class A, class B, class C, int a, int b, int c> concept Is = sizeof(A) == a && sizeof(B) == b && sizeof(C) == c;
template <int N, int M> concept Same = N == M;
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

// clang 22 reads S<2> for T and S<3> for X ("'sizeof(S<2>) == 1' (2 == 1)
// evaluated to false"); clang 19 crashes.
template <class T> constexpr bool ex = noexcept([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr)) == 10) { return 0; }((typename T::next *)nullptr));
static_assert(ex<S<1>>);

// Only X's argument. clang 19 and 22 read Q's ("'3 == 2' (3 == 2) evaluated to
// false"), as kiln did.
template <class T> constexpr bool middle = noexcept([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) requires Same<sizeof(X), 2> { return R1(); }((typename X::next *)nullptr)) == 10) { return 0; }((typename T::next *)nullptr));
static_assert(middle<S<1>>);

// clang 22 accepts; clang 19 crashes.
template <class T> constexpr int trailing = sizeof([]<class X>(X *) -> decltype([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
static_assert(trailing<S<1>> == 10);

// clang 22 finds no matching call operator; clang 19 crashes.
template <class T> constexpr int targ = []<class X, int N = sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr))>(X *) { return N; }((typename T::next *)nullptr);
static_assert(targ<S<1>> == 10);

// clang 19 and 22 crash.
template <class T> constexpr int bound = []<class X>(X *, char (*q)[sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr))]) { return sizeof(*q); }((typename T::next *)nullptr, nullptr);
static_assert(bound<S<1>> == 10);

// clang 22 accepts; clang 19 says that `member<S<1>>` is not initialized by a
// constant expression.
template <class T> constexpr int member = []<class X>(X *) {
  struct L {
    int n = sizeof([]<class Q>(Q *) requires Is<T, X, Q, 1, 2, 3> { return R1(); }((typename X::next *)nullptr));
  };
  return L{}.n;
}((typename T::next *)nullptr);
static_assert(member<S<1>> == 10);

// Three nested lambdas: T is S<1>, W is S<2>, X is S<3>, Q is S<4>. clang 19
// and 22 read S<2> for T ("'sizeof(S<2>) == 1' (2 == 1) evaluated to false").
template <class T> constexpr bool three = noexcept([]<class W>(W *) noexcept(noexcept([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) requires(Is<T, W, X, 1, 2, 3> && sizeof(Q) == 4) { return R1(); }((typename X::next *)nullptr)) == 10) { return 0; }((typename W::next *)nullptr))) { return 0; }((typename T::next *)nullptr));
static_assert(three<S<1>>);

// The value of the constraint, by overload: a wrong level chooses R2. clang 22
// accepts; clang 19 reads Q's argument for X (20, 10 and 20).
template <class T, int N> constexpr int chosen = sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
static_assert(chosen<S<1>, 2> == 10);
static_assert(chosen<S<1>, 3> == 20);
static_assert(chosen<S<1>, 1> == 20);

// A call with no dependent argument. clang 19 and 22 crash.
template <class T> constexpr bool fixed = noexcept([]<class X>(X *) noexcept(sizeof([](auto) requires(sizeof(X) == 2) { return R1(); }(0)) == 10) { return 0; }((typename T::next *)nullptr));
static_assert(fixed<S<1>>);

// A lambda that is not generic. clang 19 and 22 crash.
template <class T> constexpr bool plain = noexcept([]<class X>(X *) noexcept(sizeof([]() requires(sizeof(X) == 2) { return R1(); }()) == 10) { return 0; }((typename T::next *)nullptr));
static_assert(plain<S<1>>);

int main() {
  bool ok = ex<S<1>> && middle<S<1>> && three<S<1>> && fixed<S<1>> && plain<S<1>>;
  ok = ok && trailing<S<1>> == 10 && targ<S<1>> == 10 && bound<S<1>> == 10 && member<S<1>> == 10;
  return ok && chosen<S<1>, 2> == 10 && chosen<S<1>, 3> == 20 ? 0 : 1;
}
