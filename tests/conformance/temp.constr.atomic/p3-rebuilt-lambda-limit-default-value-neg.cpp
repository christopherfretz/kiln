// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). A
// default template argument of a member template holds two generic lambdas,
// one of which names the member template's parameter in its body and the other
// its own in its constraint. The level of the parameter is missing when the
// constraint is checked, so it is an internal error: it must be neither
// satisfied, nor false, nor left unchecked. Wanted: the constrained one is
// chosen, 1. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 19:62 error "internal error: atomic constraint 'Size<decltype(a), 4>' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class A, int N> concept Size = sizeof(A) == N;
template <class T> struct S {
  template <class X, int D = sizeof(Over{[](auto a) requires Size<decltype(a), 4> { return 'a'; }, [](auto a) { return X(); }}(1))> static int f(X) { return D; }
};
int main() { return S<int>::f(1) - 1; }
