// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). A
// parameter type of a member template holds a lambda whose constraint names
// the member template's parameter. The level of the parameter is missing when
// the constraint is checked, so it is an internal error: it must be neither
// satisfied, nor false, nor left unchecked. Wanted: `U` is char, so the type
// is C<4> and the first overload is called. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 20:70 error "internal error: atomic constraint 'sizeof(U) == 4' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N> struct C {
  char c[N];
};
template <class T> struct S {
  template <class U> static int f(U, C<sizeof(Over{[](int) requires (sizeof(U) == 4) { return 'a'; }, [](...) { return 1; }}(1))>) { return 0; }
  static int f(...) { return 1; }
};
int main() { return S<int>::f('a', C<4>{}); }
