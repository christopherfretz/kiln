// [dcl.init.list]/7, [expr.const]/5, [class.temporary]/4: an element that
// creates a temporary with a constexpr, non-trivial destructor is a
// constant expression, in and outside a template and an unevaluated
// operand; the destructor belongs to the full-expression. clang 19 and 22
// report a non-constant-expression; GCC 14.2 and 16.1 accept, too
// (docs/status/deviations.md; WP-5599).
//@ skip(clang): clang rejects each list
//@ expect: compile-ok
//@ std: c++20
struct N { int x = 5; constexpr ~N() {} };
template <class T> struct S { int x = 5; constexpr ~S() {} };
char c1{N{}.x};
char c2{S<int>{}.x};
decltype(char{N{}.x}) *p1;
decltype(char{S<long>{}.x}) *p2;
int a1[char{S<short>{}.x}];
template <class T> decltype(char{S<T>{}.x}) f(T);
int n = sizeof(f(1));
