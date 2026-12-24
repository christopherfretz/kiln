// [over.match.class.deduct]/1, /2: the implicit guide of a constructor with
// `explicit(...)` has the same specifier. Its requires-expression names the
// class's parameter and then the enclosing class's: for `Y` the first
// requirement fails, so the guide is not explicit and takes part in
// copy-initialization.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang 22 accepts it; clang 19 rejects the specifier, "substitution into constraint expression resulted in a non-constant expression"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> struct E {
    explicit(requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }) E(T) {}
  };
};
M<Y>::E a = Y{};
M<Z>::E b = Y{};
M<Z>::E c = Z{};
M<Y>::E d{Z{}};
