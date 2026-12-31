// [dcl.fct.default], [temp.point]/7. The default never needs the body
// of D<B>::operator(), even through a second default or a member initializer.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 diagnose sizeof(B) in the deleter
#include "Inputs/unused-check.h"
template<class T> struct V { U<T> u; constexpr V() {} constexpr ~V() {} };
void h(V<B> v = V<B>());
struct H { U<B> u = nullptr; H(); ~H(); };
