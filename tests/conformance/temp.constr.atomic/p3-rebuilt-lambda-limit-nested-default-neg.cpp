// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). A
// default template argument of a generic lambda holds a lambda whose
// constraint names a parameter before it, and that lambda stands in the
// default argument of another one. The level of the parameter is missing when
// the constraint is checked, so it is an internal error: it must be neither
// satisfied, nor false, nor left unchecked. Wanted: `Y` is char, so the call
// in `E` has no candidate and the program is rejected. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang 19 and 22 crash on this program
//@ skip(gcc): g++ 14.2 crashes; g++ 16.1 rejects the call
//@ diag: 14:87 error "internal error: atomic constraint 'sizeof(Y) == 4' is still value-dependent after substitution"
template <class T> int f() {
  return []<class X, int D = sizeof([]<class Y, class E = decltype([](auto) requires (sizeof(Y) == 4) { return 'a'; }(1))>(Y) { return E(); }(X()))>(X) { return D; }(T());
}
int main() { return f<char>(); }
