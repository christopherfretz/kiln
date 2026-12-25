// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). The
// trailing return type of a friend function template holds a lambda whose
// constraint names the template's parameter. The level of the parameter is
// missing when the constraint is checked, so it is an internal error: it must
// be neither satisfied, nor false, nor left unchecked. Wanted: 1 for int and 4
// for char. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 21:77 error "internal error: atomic constraint 'sizeof(U) == sizeof(T)' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N> struct C {
  char c[N];
};
template <class T> struct S {
  T t;
  template <class U> friend auto f(S, U) -> C<sizeof(Over{[](int) requires (sizeof(U) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; }
};
int main() { return sizeof(f(S<int>{}, 1)) * 10 + sizeof(f(S<int>{}, 'a')) - 14; }
