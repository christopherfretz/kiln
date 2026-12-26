// [temp.inst]/5, [basic.def.odr]/13 (WP-6464): a function template specialization that a default
// argument in an ordinary class or function names only as a template argument, `B<&f<1>>`, is
// defined in each translation unit and is one function in the program: one address, and the
// variable it reads is started once, also when nothing but the argument names the function.
//@ expect: run
//@ std: c++20
//@ unit: Inputs/template-argument-use-function-tu2.cpp
//@ stdout: 1 1 1 111 1111
#include "Inputs/template-argument-use-function-two-tu.h"
extern "C" int printf(const char *, ...);
int started;
int main() {
  Fns a{Member().pointer(0), Member().reference(0), from_lambda()}, b = from_other();
  printf("%d %d %d %d %d\n", a.a == b.a, a.b == b.b, a.c == b.c, a.a() + a.b() + a.c(), started);
}
