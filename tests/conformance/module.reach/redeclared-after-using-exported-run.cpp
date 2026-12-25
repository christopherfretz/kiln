// [over.match.viable]/2.3, [module.interface]/6: in a module interface, an
// exported function redeclared after an exported using-declaration, with a
// default argument: the importer sees the redeclaration, which is exported
// with the function, through both names. GCC 14 and 16.1 agree; clang 22
// and 19 see it through neither. A redeclaration that is not exported:
// redeclared-after-using-not-exported-run.cpp (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ module: redeclared_exported=Inputs/redeclared-after-using-exported.cppm
import redeclared_exported;
int main() { return n::f(0) == 5 && q::f(0) == 5 ? 0 : 1; }
