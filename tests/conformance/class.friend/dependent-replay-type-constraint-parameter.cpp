// [expr.prim.req], [temp.constr.atomic]: a requires-expression with a private
// constructor in the type-constraint of a template parameter or of a generic
// lambda's parameter keeps the answer of the pattern, true, as in clang 22.
// clang 19 and g++ check it again and reject both uses.
//@ expect: compile-ok
//@ requires: clang>=22
//@ std: c++20

template <class T, int N> concept Big = N > 0;
template <class Z> struct R;
template <class T> int f(T);
class C {
  constexpr C(int) {}
  friend struct R<int>;
  friend int f<int>(int);
};
template <class Z> struct R {
  template <Big<(requires { C(1); } ? 4 : 0)> T> struct N {};
};
template <class T> int f(T) {
  return [](Big<(requires { C(1); } ? 4 : 0)> auto) { return 1; }(1);
}
R<int>::N<int> n1;
R<long>::N<int> n2;
int u = f(1) + f(1L);
