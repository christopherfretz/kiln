// [temp.res]: a requires-expression with a private constructor has the value
// true in the pattern, so an array bound and a bit-field width it makes invalid
// are errors of the definition (g++ waits for an instantiation).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:12 error "'arr' declared as an array with a negative size"
//@ diag: 18:7 error "named bit-field 'bit' has zero width"

template <class Z> struct R;
class C {
  constexpr C(int) {}
  friend struct R<int>;
};
template <class Z> struct R {
  // Never instantiated.
  char arr[(requires { C(1); }) ? -1 : 4];
  int bit : (requires { C(1); } ? 0 : 4);
};
