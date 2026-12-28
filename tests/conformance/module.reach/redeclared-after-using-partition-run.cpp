// [module.reach]/1, /3, [over.match.viable]/2.3: a default argument that another
// interface partition adds is used by the importer: the primary interface
// depends on the partition, which is necessarily reachable. Through a
// using-declaration as through the name itself. clang 22 and 19 use it for
// B().m(0) only, GCC 14 for none of the four, GCC 16.1 for the two calls of
// f (docs/status/deviations.md, WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ module: redeclared_parts:a=Inputs/redeclared-after-using-part-a.cppm
//@ module: redeclared_parts:b=Inputs/redeclared-after-using-part-b.cppm
//@ module: redeclared_parts=Inputs/redeclared-after-using-parts.cppm
//@ stdout: 5 5 5 5
import redeclared_parts;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d %d\n", q::f(0), D().m(0), n::f(0), B().m(0)); }
