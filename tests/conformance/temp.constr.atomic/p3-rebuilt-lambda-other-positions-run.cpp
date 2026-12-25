// [temp.constr.atomic]/3, [temp.param]/18: a constrained lambda in a default
// template argument or in the type of a non-type template parameter, whose
// constraint names a parameter before it, where the answer does not need that
// parameter or needs only what the lambda's own parameter gives. These
// positions are not among those where the lambda waits for the levels around
// it (spec/sema-lambda.md §9); a change there must not refuse them (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 crashes on `type` and `types`, clang 19 rejects them
//@ skip(gcc): g++ rejects a lambda in the type of a template parameter
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class A, int N> concept Size = sizeof(A) == N;
template <class X> using Int = int;

// The first operand of `||` decides, or the alias drops `X`.
template <class T> struct S {
  int v = 0;
  template <class X, class D = decltype([](int) requires (sizeof(T) == 4) || (sizeof(X) == 9) { return 7; })> static int either(X) { return D()(0); }
  template <class X, class D = decltype([](int) requires Size<T, 4> || Size<X, 9> { return 7; })> static int concepts(X) { return D()(0); }
  template <class X, class D = decltype([](int) requires Size<Int<X>, 4> { return 7; })> static int alias(X) { return D()(0); }
  template <class X, class D = decltype([](auto) { return []() requires (sizeof(T) == 4) || (sizeof(X) == 9) { return 7; }(); })> static int inside(X) { return D()(0); }
  S() = default;
  template <class X, class D = decltype([](int) requires (sizeof(T) == 4) || (sizeof(X) == 9) { return 7; })> S(X) : v(D()(0)) {}
  template <class X, class D = decltype([](int) requires (sizeof(T) == 4) || (sizeof(X) == 9) { return 7; })> static constexpr int variable = D()(0);
  template <class X, class D = decltype([](int) requires (sizeof(T) == 4) || (sizeof(X) == 9) { return 7; })> friend int fr(S, X) { return D()(0); }
};

// The type of a non-type parameter of a generic lambda: X is T, or is the
// inner lambda's own argument.
template <class T> int type() {
  return []<class X, decltype([](auto) requires (sizeof(X) == 4) { return 1; }(1)) N = 3>(X) { return N; }(T());
}
template <class T> int types() {
  auto l = []<class X, decltype(Over{[](auto) requires (sizeof(X) == 4) { return 1; }, [](...) { return 'a'; }}(X())) N>(X) { return (int)sizeof(N); };
  return l.template operator()<int, 1>(1) * 10 + l.template operator()<char, 'a'>('a');
}

int main() {
  if (S<int>::either(1) != 7 || S<int>::either('a') != 7) return 1;
  if (S<int>::concepts(1) != 7 || S<int>::concepts('a') != 7) return 2;
  if (S<int>::alias(1) != 7 || S<int>::alias('a') != 7) return 3;
  if (S<int>::inside(1) != 7 || S<int>::inside('a') != 7) return 4;
  if (S<int>(1).v != 7 || S<int>('a').v != 7) return 5;
  if (S<int>::variable<int> != 7 || S<int>::variable<char> != 7) return 6;
  if (fr(S<int>(), 1) != 7 || fr(S<int>(), 'a') != 7) return 7;
  if (type<int>() != 3) return 8;
  if (types<int>() != 41) return 9;
  return 0;
}
