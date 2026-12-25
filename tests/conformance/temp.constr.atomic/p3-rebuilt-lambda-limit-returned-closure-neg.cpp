// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). The
// return type of a generic lambda is the closure type of a lambda whose
// constraint names the outer one's parameter. That closure leaves the
// declarator: built anew for each use, it would be numbered in the order of
// the uses, and two files could give one symbol to two functions. The level of
// the parameter is missing when the constraint is checked, so it is an
// internal error: it must be neither satisfied, nor false, nor left unchecked.
// Wanted: 1 for int and 4 for char. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 19:62 error "internal error: atomic constraint 'sizeof(X) == sizeof(T)' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T> int f() {
  auto l = []<class X>(X) -> decltype(Over{[](int) requires (sizeof(X) == sizeof(T)) { return 1; }, [](...) { return 4; }}) { return {}; };
  return l(1)(1) * 10 + l('a')(1);
}
int main() { return f<int>() - 14; }
