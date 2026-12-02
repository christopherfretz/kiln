// [over.match.class.deduct]/1, /3, [over.match.list]/1, [dcl.fct.spec]/3,
// [temp.deduct.general]/7 (WP-3861): the guide an alias template forms
// from a constructor template keeps the constructor template's
// value-dependent explicit-specifier, substituted with the deduced
// arguments; one that evaluates to false (`U{} == U{}` through an operator
// found by argument-dependent lookup, `sizeof(char) > 1`) is not explicit,
// so copy-list-initialization may select it. GCC 16.1 agrees; the same
// guides without the alias are accepted by clang as well (the controls).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 treat the alias guide as explicit ("class template argument deduction for 'PA' selected an explicit constructor for copy-list-initialization") although its explicit-specifier evaluates to false
namespace lib {
struct Z {};
constexpr bool operator==(Z, Z) { return false; }
}
template <class T> struct P {
  template <class U> explicit(U{} == U{}) P(U, T) {}
};
template <class T> using PA = P<T>;
PA p = {lib::Z{}, 1};
static_assert(__is_same(decltype(p), P<int>));

template <class T> struct P2 {
  template <class U> explicit(sizeof(U) > 1) P2(U, T) {}
};
template <class T> using PB = P2<T>;
PB q = {'c', 1};
static_assert(__is_same(decltype(q), P2<int>));

// Controls: the class template itself.
P pc = {lib::Z{}, 1};
static_assert(__is_same(decltype(pc), P<int>));
P2 qc = {'c', 1L};
static_assert(__is_same(decltype(qc), P2<long>));
