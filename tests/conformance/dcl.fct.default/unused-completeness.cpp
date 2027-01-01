// [dcl.fct.default], [temp.point]/7. The default never needs the body
// of D<B>::operator(), also when another default names the same destructor.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 diagnose sizeof(B) in the deleter
#include "Inputs/unused-check.h"
void h(U<B> v = nullptr);
struct H { U<B> u = nullptr; H(); ~H(); };
template<class T> void t() { U<B> u; }
