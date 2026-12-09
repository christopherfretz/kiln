// [expr.prim.id.qual]/2-3, [temp.explicit]: an explicit instantiation's
// declarator-id nested-name-specifier is declarative and shall not start
// with a computed-type-specifier (`decltype(...)`), even though explicit
// instantiations are exempt from `-Wtemplate-in-declaration-name` and DR482
// `-Wextra-qualification` (docs/status/deviations.md).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ skip(clang): clang 19/22 accept decltype(...) in an explicit instantiation declarator-id nested-name-specifier (docs/status/deviations.md)
//@ diag: 32:28 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"
//@ diag: 33:35 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"
//@ diag: 34:27 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"
//@ diag: 35:34 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"
//@ diag: 36:28 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"
//@ diag: 37:27 error "a 'decltype' specifier cannot be used in a declarative nested name specifier"

struct A {
  template <class T> void f(T) {}
  template <class T> static int v;
};
template <class T> int A::v = 0;

template <class T> struct B {
  void m() {}
  static int s;
};
template <class T> int B<T>::s = 0;

A a;
B<int> b;

template void decltype(a)::f<int>(int);
extern template void decltype(a)::f<long>(long);
template int decltype(a)::v<int>;
extern template int decltype(a)::v<long>;
template void decltype(b)::m();
template int decltype(b)::s;
