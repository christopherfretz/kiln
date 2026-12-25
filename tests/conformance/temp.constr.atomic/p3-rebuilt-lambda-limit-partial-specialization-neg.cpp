// [temp.constr.atomic]/3: a limit of kiln, not of the language (WP-6185). The
// arguments of a partial specialization of a member template hold a lambda
// whose constraint names the specialization's own parameter. The level of the
// parameter is missing when the constraint is checked, so it is an internal
// error: it must be neither satisfied, nor false, nor left unchecked. Wanted:
// `U` is char, the call has no candidate, the primary template is chosen and
// `v` is 0. (WP-5697)
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's
//@ skip(gcc): the limit is kiln's
//@ diag: 20:61 error "internal error: atomic constraint 'sizeof(U) == 4' is still value-dependent after substitution"
template <int N> struct C {
  char c[N];
};
template <class T> struct S {
  template <class U, class V> struct P {
    static constexpr int v = 0;
  };
  template <class U> struct P<U, C<sizeof([](int) requires (sizeof(U) == 4) { return 'a'; }(1))>> {
    static constexpr int v = 1;
  };
};
int main() { return S<int>::P<char, C<1>>::v; }
