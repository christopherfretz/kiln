// [expr.prim.req.general]/5: a requirement with a list first checked for
// `T = int` is false also when the specialization for `A`, where it holds,
// comes from a module file; the answers are those of
// `template-requirement-braces-order-run.cpp` (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ module: template_requirement_braces=Inputs/template_requirement_braces.cppm
//@ stdout: 1 2
import template_requirement_braces;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", f(A()), f(1)); }
