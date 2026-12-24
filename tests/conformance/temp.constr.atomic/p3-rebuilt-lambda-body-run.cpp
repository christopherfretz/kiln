// [temp.constr.atomic]/3: a constrained lambda in an unevaluated or
// constant-evaluated operand in the body of a generic lambda in a template
// names the outer lambda's parameter `X`; the inner argument has the next size.
// At clang 19 compatibility kiln read the inner argument for `X` and chose the
// other overload, without a diagnostic; at 22 it did not (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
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
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N, int M> concept Same = N == M;

template <class T, int N> int in_sizeof() {
  return []<class X>(X *) { return (int)sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)); }((typename T::next *)nullptr);
}
template <class T, int N> int in_if_constexpr() {
  return []<class X>(X *) {
    if constexpr (sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) == 10)
      return 10;
    else
      return 20;
  }((typename T::next *)nullptr);
}
// One generic lambda, called with S<2>, S<1> and S<3>.
template <class T, int N> int calls() {
  auto l = []<class X>(X *) { return (int)sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)); };
  return l((typename T::next *)nullptr) * 10000 + l((T *)nullptr) * 100 + l((typename T::next::next *)nullptr);
}

int main() {
  if (in_sizeof<S<1>, 2>() != 10)
    return 1;
  if (in_sizeof<S<1>, 3>() != 20)
    return 2;
  if (in_if_constexpr<S<1>, 2>() != 10)
    return 3;
  if (in_if_constexpr<S<1>, 3>() != 20)
    return 4;
  if (calls<S<1>, 2>() != 102020)
    return 5;
  if (calls<S<1>, 3>() != 202010)
    return 6;
  return 0;
}
