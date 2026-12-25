// [temp.res.general]/6: a nothrow trait over a non-dependent type needs the
// exception specification of its implicit constructor; the class template
// member's `noexcept` ([temp.inst]/16) or default member initializer
// ([except.spec]/7.3) it rests on is ill-formed. No diagnostic is required
// while the template has no instantiation, nor for a discarded statement
// ([stmt.if]/2), and g++ gives none; clang diagnoses it at the definition
// (WP-5832).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
template <class U> struct Spec { Spec() noexcept(U::nope); };
template <class U> struct Init { int i = U::nope; };
struct S { Spec<int> s; };
struct I { Init<int> i; };
struct D { S s; };
struct B : Spec<int> {};

template <class T> int function() { return __is_nothrow_constructible(S) + __is_nothrow_constructible(I); }
template <class T> int base() { return __is_nothrow_constructible(B); }
template <class T> int deeper() { return __is_nothrow_constructible(D); }
template <class T> struct Class {
  bool member = __is_nothrow_constructible(S);
  int bits : __is_nothrow_constructible(I) + 1;
  int f() { return __is_nothrow_constructible(D); }
  template <class U> int g() { return __is_nothrow_constructible(S); }
};
template <class T> int sw(int i) {
  switch (i) {
  case __is_nothrow_constructible(I): return 1;
  }
  return 2;
}
template <class T, bool B = __is_nothrow_constructible(S)> int argument() { return B; }
template <class T> int call(T, bool b = __is_nothrow_constructible(I)) { return b; }
template <class T> concept Unused = __is_nothrow_constructible(S);
auto lambda = [](auto) { return __is_nothrow_constructible(I); };

// Instantiated, with the ill-formed operand in the discarded branch.
template <class T> int discarded() {
  if constexpr (sizeof(int) == 1)
    return __is_nothrow_constructible(S);
  else
    return 0;
}
template <class T> int dependent_discarded() {
  if constexpr (sizeof(T) == 1)
    return __is_nothrow_constructible(I);
  else
    return 0;
}

int main() { return discarded<int>() + dependent_discarded<int>() + call(0, false); }
