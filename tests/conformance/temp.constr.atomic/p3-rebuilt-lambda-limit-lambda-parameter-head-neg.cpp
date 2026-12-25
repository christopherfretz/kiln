// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). The
// type of a non-type template parameter of a generic lambda holds a lambda
// that is not generic, whose constraint names a parameter before it. The level
// of the parameter is missing when the constraint is checked, so it is an
// internal error: it must be neither satisfied, nor false, nor left unchecked.
// Wanted: `N` is an int for int and a char for char, 41. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): g++ rejects a lambda in the type of a template parameter
//@ diag: 17:56 error "internal error: atomic constraint 'sizeof(X) == 4' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T> int f() {
  auto l = []<class X, decltype(Over{[](int) requires (sizeof(X) == 4) { return 1; }, [](...) { return 'a'; }}(1)) N>(X) { return (int)sizeof(N); };
  return l.template operator()<int, 1>(1) * 10 + l.template operator()<char, 'a'>('a');
}
int main() { return f<int>() - 41; }
