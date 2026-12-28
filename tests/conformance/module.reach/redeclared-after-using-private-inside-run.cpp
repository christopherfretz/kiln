// [module.reach]/3 with [namespace.udecl]/9 note 4: inside of the private module
// fragment a using-declaration of the interface sees what the fragment adds, a
// default argument or an array bound. Its importers do not:
// redeclared-after-using-private-run.cpp (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see what a redeclaration adds
//@ module: redeclared_private_inside=Inputs/redeclared-after-using-private-inside.cppm
//@ stdout: 5 5 3
import redeclared_private_inside;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d\n", inside_namespace(), inside_member(), inside_bound()); }
