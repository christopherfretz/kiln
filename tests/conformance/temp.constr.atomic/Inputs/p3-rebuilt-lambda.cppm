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
template <class T, int N> constexpr int chosen = sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return S<10>(); }, [](const void *) { return S<20>(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
template <class T, int N> int size() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return S<10>(); }, [](const void *) { return S<20>(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T> struct Members {
  template <class X> using No = decltype([](auto) requires (sizeof(X) == 9) { return 1; });
  template <class X> using Yes = decltype([](auto) requires (sizeof(X) == sizeof(T)) { return 1; });
  template <class X, int D = (int)sizeof(Over{[](auto) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](auto) { return 1; }}(0))> static int value(X) { return D; }
};
template <class D> constexpr bool callable(D d) { return requires { d(0); }; }
inline int in_module() { return Members<int>::value(1) + callable(Members<int>::No<int>()); }
}
