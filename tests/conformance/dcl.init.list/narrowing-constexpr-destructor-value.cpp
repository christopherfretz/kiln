// The same element is still checked by its value ([dcl.init.list]/7;
// narrowing-constexpr-destructor.cpp, WP-5599).
//@ skip(clang): clang reports a non-constant-expression
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:15 error "constant expression evaluates to 500 which cannot be narrowed to type 'char'"
//@ diag: 12:15 error "constant expression evaluates to 500 which cannot be narrowed to type 'char'"
template <class T> struct S { int x = 500; constexpr ~S() {} };
struct N { int x = 500; constexpr ~N() {} };
// In an unevaluated operand and not.
decltype(char{S<int>{}.x}) *p;
char c = char{N{}.x};
