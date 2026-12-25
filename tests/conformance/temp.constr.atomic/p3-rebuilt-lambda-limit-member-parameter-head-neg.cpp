// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). The
// type of a non-type template parameter of a member template holds a lambda
// whose constraint names a parameter before it. The level of the parameter is
// missing when the constraint is checked, so it is an internal error: it must
// be neither satisfied, nor false, nor left unchecked. Wanted: `U` is char, so
// the first overload is no candidate and the second is called, 0. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): g++ rejects a lambda in the type of a template parameter
//@ diag: 13:49 error "internal error: atomic constraint 'sizeof(U) == 4' is still value-dependent after substitution"
template <class T> struct S {
  template <class U, decltype([](int) requires (sizeof(U) == 4) { return 1; }(1)) N> static int f(U) { return N; }
  template <class U, int N> static int f(...) { return 0; }
};
int main() { return S<int>::f<char, 1>('a'); }
