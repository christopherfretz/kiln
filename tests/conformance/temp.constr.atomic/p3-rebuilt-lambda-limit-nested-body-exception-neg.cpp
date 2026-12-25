// [temp.constr.atomic]/3: a limit of kiln at clang 19 compatibility, not of
// the language (WP-6185). A generic lambda stands in the body of another one,
// and its exception specification holds a third whose constraint names its
// parameter. The level of the parameter is missing when the constraint is
// checked, so it is an internal error: it must be neither satisfied, nor
// false, nor left unchecked. Wanted, and the answer at clang 22 compatibility
// (p3-rebuilt-lambda-nested-body-run.cpp): 1 for int and 4 for char. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 20:69 error "internal error: atomic constraint 'sizeof(X) == 4' is still value-dependent after substitution"
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T> int exception() {
  return [](auto) {
    auto l = []<class X>(X) noexcept(sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1)) == 1) {};
    return (noexcept(l(1)) ? 1 : 4) * 10 + (noexcept(l('a')) ? 1 : 4);
  }(0);
}
int main() { return exception<int>() - 14; }
