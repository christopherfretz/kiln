// The declaration an instantiated call finds through a block-scope
// using-declaration (WP-6763, spec/ast.md §8.8, [namespace.udecl]/1): the
// callee names the shadow, `(UsingShadow 'g')`, for a function template, an
// overload set, a function beside a block-scope declaration, explicit
// template arguments, an address and a branch of `if constexpr`; through a
// using-directive it names the function template. clang 22 and 19 name the
// same declarations.
//@ expect: ast
//@ std: c++20
//@ oracle: none
//@ skip(clang): the clang dump normalizer does not print function template specializations yet (spec/ast-dump.md §5)
//@ ast-filter: spec_
namespace d {
template <class A> int g(A);
template <class A> int g(A, A);
int o(int);
}

template <class T> int spec_plain(T t) {
  using d::g;
  return g(t) + g(t, t);
}

template <class T> int spec_beside(T t) {
  using d::o;
  int o(int, int);
  return o(t);
}

template <class T> int spec_args(T t) {
  using d::g;
  int (*p)(T) = &g;
  return p(t) + g<T>(t);
}

template <class T> int spec_block(T t) {
  if constexpr (T(1) != T(0)) {
    using d::g;
    return g(t);
  }
}

template <class T> int spec_directive(T t) {
  using namespace d;
  return g(t);
}

int use = spec_plain(1) + spec_beside(1) + spec_args(1) + spec_block(1) + spec_directive(1);
