// The clang 19 twin of emission-gnu-inline-extern-ir.cpp (same program; the IR differs between the releases).
// [dcl.inline] (GNU extension): an `extern inline` function with the
// `gnu_inline` attribute is defined by another unit (the library); at -O0
// this unit only references its symbol. The emission query answers
// Elsewhere(GnuInline) (spec/abi.md "Emission query").
//@ std: c++20
//@ expect: ir
//@ requires: clang<22
extern inline __attribute__((gnu_inline)) int gi(int x) { return x + 1; }
int use(int y) { return gi(y); }
