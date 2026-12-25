// [module.reach]/3 note: "Whether a declaration is exported has no bearing on
// whether it is reachable". The base class is not exported, the class with the
// using-declaration is: a call sees the default argument the module adds to the
// base class's member (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ module: redeclared_hidden_base=Inputs/redeclared-after-using-hidden-base.cppm
//@ stdout: 5
import redeclared_hidden_base;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", D().m(0)); }
