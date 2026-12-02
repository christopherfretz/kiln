// [dcl.inline] (GNU extension): an `extern inline` function with the
// `gnu_inline` attribute is defined by another unit (the library); at -O0
// this unit only references its symbol. The emission query answers
// Elsewhere(GnuInline) (spec/abi.md "Emission query").
// The IR is release-specific: pinned to clang 22 here and to clang 19 in its twin
// emission-gnu-inline-extern-ir-19.cpp.
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
extern inline __attribute__((gnu_inline)) int gi(int x) { return x + 1; }
int use(int y) { return gi(y); }
