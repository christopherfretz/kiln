// [temp.constr.atomic]/3: the body of a constrained lambda in the `noexcept`
// of a generic lambda defines a class or an enumeration; its constraint names
// the outer parameter `X`, whose argument is S<2>. kiln read the inner
// argument, S<3>, and chose the other overload with no diagnostic (WP-5697).
// Nothing forbids a type definition in the body of a lambda in an unevaluated
// operand; [dcl.fct]/13 (C++20) speaks of return and parameter types only.
// clang 19 and 22 agree. g++ 14.2 and 16.1 reject every type defined inside
// `sizeof`, also in a lambda's body; with -fpermissive 16.1 agrees on all but
// `friends`.
//@ std: c++20
//@ expect: run
//@ exit: 0
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
  void m() {}
};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N, int M> concept Same = N == M;

template <class T, int N> bool binding() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { struct P { int a, b; } p{}; auto [u, v] = p; (void)u; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T, int N> bool enumeration() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { enum E { a = sizeof(X) }; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T, int N> bool anonymous_union() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { union { int a; float b; }; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T, int N> bool nested_lambda() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { struct L { static auto f() { return [](auto w) { return w; }; } }; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T, int N> bool using_member() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { struct L : X { using X::m; using typename X::next; }; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T, int N> bool friends() {
  return noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { struct A {}; struct L { friend struct A; friend X; }; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}

int main() {
  if (!binding<S<1>, 2>())
    return 1;
  if (binding<S<1>, 3>())
    return 2;
  if (!enumeration<S<1>, 2>())
    return 3;
  if (enumeration<S<1>, 3>())
    return 4;
  if (!anonymous_union<S<1>, 2>())
    return 5;
  if (anonymous_union<S<1>, 3>())
    return 6;
  if (!nested_lambda<S<1>, 2>())
    return 7;
  if (nested_lambda<S<1>, 3>())
    return 8;
  if (!using_member<S<1>, 2>())
    return 9;
  if (using_member<S<1>, 3>())
    return 10;
  if (!friends<S<1>, 2>())
    return 11;
  if (friends<S<1>, 3>())
    return 12;
  return 0;
}
