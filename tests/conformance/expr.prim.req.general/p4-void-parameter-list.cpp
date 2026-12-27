// [dcl.fct]/4, [expr.prim.req.general]/4: a list that is one unnamed
// parameter of non-dependent type `void` is empty, in a requires-expression
// too (WP-6276). GCC agrees; clang makes the expression false when it is
// substituted.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang gives false for a substituted requires-expression with the list `(void)`
template <class T> concept Empty = requires(void) { T(); };
static_assert(Empty<int> && !Empty<int &>);
static_assert(requires(void) { 1; });
using Void = void;
template <class T> concept Alias = requires(Void) { T(); };
static_assert(Alias<int> && !Alias<int &>);
template <class T> struct Outer {
  template <class U> static constexpr bool both = requires(void) { T(); U(); };
};
static_assert(Outer<int>::both<int> && !Outer<int>::both<int &> && !Outer<int &>::both<int>);
