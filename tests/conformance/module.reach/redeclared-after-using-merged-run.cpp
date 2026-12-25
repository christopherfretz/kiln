// [module.global.frag]: a header's class, with a default argument added after the
// using-declaration, reaches this file twice: in the global module fragment of a
// module this file does not import itself, and by its own #include. The call uses
// the default argument (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ module: redeclared_header_user=Inputs/redeclared-after-using-header-user.cppm
//@ module: redeclared_header_between=Inputs/redeclared-after-using-header-between.cppm
//@ stdout: 5 5
import redeclared_header_between;
#include "Inputs/redeclared-after-using-class.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", D().m(0), through_z()); }
