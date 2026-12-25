// The templates of ../p3-rebuilt-lambda-module-run.cpp (WP-5697).
export module rebuilt_lambda;
export {
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <int N, int M> concept Same = N == M;
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T, int N> using Spec = decltype([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) requires Same<sizeof(X), N> { return 1; }((typename X::next *)nullptr)) != 0) { return 0; }((typename T::next *)nullptr));
template <class T, int N> constexpr int chosen = sizeof([]<class X>(X *) -> S<sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return S<10>(); }, [](const void *) { return S<20>(); }}((typename X::next *)nullptr))> { return {}; }((typename T::next *)nullptr));
template <class T, int N> int size() {
  return sizeof([]<class X>(X *) -> S<sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return S<10>(); }, [](const void *) { return S<20>(); }}((typename X::next *)nullptr))> { return {}; }((typename T::next *)nullptr));
}
}
