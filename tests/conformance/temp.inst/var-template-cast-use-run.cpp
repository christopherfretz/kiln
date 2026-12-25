//@ expect: run
//@ std: c++20
// WP-5674: the instantiation of a template makes every use that the check of a
// C-style or functional cast with a value-dependent operand leaves out in the
// definition: a default argument, also one inside another default argument, a
// default member initializer, a constructor template, a conversion function and
// the destructor of the cast's temporary.
#include "Inputs/var-template-cast-use.h"
// The check of the cast in `never` instantiates the body of `deduced` for its
// type; what that body uses is used there.
template<class U> struct Deep { int a; Deep(int x, int y = value<9>()) : a(x + y) {} };
template<class X> auto deduced(X x) { return Deep<X>(x).a; }
template<class X> struct Outer { int a; Outer(int x, int y = deduced(X(2))) : a(x + y) {} };
template<class T> int never() { return Outer<int>(D(0)).a; }
int main() { return deduced(3) == 12 && cast<int>() == 42 && made == 7 + 3 && gone == 4 ? 0 : 1; }
