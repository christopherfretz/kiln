// [temp.param], [temp.constr.op]: the closure whose type is a template
// parameter's has a call operator that the other argument does not satisfy.
// That is an ordinary error, with written references recorded too
// (WP-6265).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 8:43 error "no matching function for call to object of type 'S<int>::(lambda at"
template <class D> int call(D d) { return d(0); }
template <class T> struct S {
  template <class X, decltype([](auto) requires (sizeof(X) == 9) { return 1; }) V = {}> static int no(X) { return call(V); }
};
int a = S<int>::no(1);
