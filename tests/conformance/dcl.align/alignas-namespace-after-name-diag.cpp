// [namespace.def]/1, [dcl.align]/1: alignas after a namespace name is rejected
// as a misplaced attribute list in clang 22+ (see *-19-diag.cpp for clang 19).
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang>=22
//@ strict-diags
//@ diag: 9:13 error "an attribute list cannot appear here"
//@ diag: 10:16 error "an attribute list cannot appear here"
namespace N alignas(8) {}
namespace A::B alignas(8) {}
