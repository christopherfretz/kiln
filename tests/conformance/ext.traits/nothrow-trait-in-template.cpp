// [except.spec]/13, [meta.unary.prop]: `__is_nothrow_constructible` and
// `__is_nothrow_assignable` over a type that depends on no template
// parameter need the exception specification of the implicit member they
// call, also where a template is defined. kiln answered "can throw" there
// unless an earlier use had computed it (WP-5832).
//@ std: c++17
//@ expect: run
#include "Inputs/nothrow-trait-in-template.h"
#include "Inputs/nothrow-trait-in-template-checks.h"

// The values at run time.
template <class Q> int value() {
  return (function_ctor::f<Q>() << 0) | (function_ctor_t::f<Q>() << 1) |
         (function_assign::f<Q>() << 2) | (function_assign_t::f<Q>() << 3);
}
int main() { return value<char>() == 5 ? 0 : 1; }
