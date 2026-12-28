// A function of the global module fragment, named by an exported
// using-declaration and redeclared in the purview, not exported, with a
// default argument. kiln and clang 22/19 do not see the default argument
// in the importer: a using-declaration sees the redeclarations that a name
// found directly sees. By the text they should: a declaration is reachable
// exported or not ([module.reach]/3), and [over.match.viable]/2.3 asks for
// a reachable one; GCC 14 and 16.1 call `f(int, int)`
// (docs/status/deviations.md, WP-5941).
//@ expect: run
//@ std: c++20
//@ module: redeclared_not_exported=Inputs/redeclared-after-using-not-exported.cppm
import redeclared_not_exported;
int main() { return q::f(0) == 2 ? 0 : 1; }
