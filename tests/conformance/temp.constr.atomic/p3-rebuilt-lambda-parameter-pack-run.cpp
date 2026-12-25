// [temp.constr.atomic]/3, [expr.sizeof]/5: as p3-rebuilt-lambda-parameter-run,
// for the return type of the outer lambda, and for its function parameter pack
// `p` of the two types S<2> * and S<3> *: a fold over it and its length, in the
// constraint and in the body of the inner lambda. kiln rejected these or
// stopped with an internal error (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on this program
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <class T> int one() {
  return sizeof([]<class X>(X *p) -> S<sizeof([]<class Q>(Q *) requires(sizeof(*p) == 2) { return S<10>(); }((typename X::next *)nullptr))> { return {}; }((typename T::next *)nullptr));
}
template <class T> int fold() {
  return sizeof([]<class... X>(X *...p) -> S<sizeof([]<class Q>(Q *) requires((sizeof(*p) + ...) == 5 && sizeof...(p) == 2) { return S<10>(); }((T *)nullptr))> { return {}; }((typename T::next *)nullptr, (S<3> *)nullptr));
}
template <class T> int types() {
  return sizeof([]<class... X>(X *...) -> S<sizeof([]<class Q>(Q *) requires((sizeof(X) + ...) == 5 && sizeof...(X) == 2) { return S<10>(); }((T *)nullptr))> { return {}; }((typename T::next *)nullptr, (S<3> *)nullptr));
}
template <class T> int length() {
  return sizeof([]<class... X>(X *...p) -> S<sizeof([]<class Q>(Q *) requires(sizeof...(p) == 2) { return S<sizeof...(p) * 5>(); }((T *)nullptr))> { return {}; }((typename T::next *)nullptr, (S<3> *)nullptr));
}
template <class T> int body() {
  return sizeof([]<class... X>(X *...p) -> S<sizeof([]<class Q>(Q *) { return S<sizeof...(p) * 5>(); }((T *)nullptr))> { return {}; }((typename T::next *)nullptr, (S<3> *)nullptr));
}
template <class T> bool exception() {
  return noexcept([]<class... X>(X *...p) noexcept(sizeof([](auto) requires(sizeof...(p) == 2 && (sizeof(*p) + ...) == 5) { return 1; }(0)) != 0) {}((typename T::next *)nullptr, (S<3> *)nullptr));
}

int main() {
  if (one<S<1>>() != 10)
    return 1;
  if (fold<S<1>>() != 10)
    return 2;
  if (types<S<1>>() != 10)
    return 3;
  if (length<S<1>>() != 10)
    return 4;
  if (body<S<1>>() != 10)
    return 5;
  if (!exception<S<1>>())
    return 6;
  return 0;
}
