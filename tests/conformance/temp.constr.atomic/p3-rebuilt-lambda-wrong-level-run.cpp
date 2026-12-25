// [temp.constr.atomic]/3: the constraint of the inner lambda names `X`, the
// parameter of the generic lambda around it, whose argument is S<2>. kiln
// read the inner lambda's own argument, S<3>, and so chose the other overload
// with no diagnostic (WP-5697). clang 19 does the same (the program returns 2);
// clang 22 chooses the right one and crashes when it emits `size`. g++ 14.2 and
// 16.1 return 0.
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 reads S<3> for X and returns 2; clang 22 crashes in code generation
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

template <class T, int N> int size() {
  return sizeof([]<class X>(X *) -> S<sizeof(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr))> { return {}; }((typename T::next *)nullptr));
}

int main() {
  if (size<S<1>, 1>() != 20)
    return 1;
  if (size<S<1>, 2>() != 10)
    return 2;
  if (size<S<1>, 3>() != 20)
    return 3;
  return 0;
}
