// [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8 (WP-4861): closures in
// `export namespace N { ... }` and closures formed via alias templates inside
// `namespace N { export { ... } }` share the namespace's primary declaration
// numbering stream, producing distinct `_ZNK1NW1mUlvE_clEv` and
// `_ZNK1NW1mUlvE0_clEv` symbols and returning 12.
//
// Deviation (docs/status/deviations.md, WP-4861): both clang 19 and clang 22
// collide both closures at `_ZNK1NW1mUlvE_clEv` and miscompile to 11.
//@ std: c++23
//@ module: m=Inputs/reopened-namespace-export.cppm
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 collide reopened-namespace module closures at _ZNK1NW1mUlvE_clEv and miscompile to 11 instead of 12 (docs/status/deviations.md)
import m;

int main() { return run() == 12 ? 0 : 1; }
