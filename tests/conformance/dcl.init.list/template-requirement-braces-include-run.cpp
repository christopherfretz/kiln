// `template-requirement-braces-pch-run.cpp` and `-module-run.cpp` with their
// header included as source (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 2
#include "Inputs/template_requirement_braces.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", f(A()), f(1)); }
