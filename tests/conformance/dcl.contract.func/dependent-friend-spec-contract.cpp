// [dcl.contract.func]/1, [temp.friend]/1.3, [basic.scope.param]/1: a
// dependent friend function template specialization's late-parsed
// function-contract-specifier-seq is replayed with the declarator's
// parameters in scope. GCC 16.1 agrees.
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ oracle: gcc
template<class T> void g(T t) pre(t > 0) {}
template<class T> struct A {
  friend void g<T>(T t) pre(t > 0);
};
A<int> a;
