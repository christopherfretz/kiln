// [namespace.def]/1, [dcl.align]/1: alignas after a namespace name is checked
// as a namespace attribute in clang 19 (see *-diag.cpp for clang 22+).
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ strict-diags
//@ diag: 11:13 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 12:16 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 12:16 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 12:16 error "'alignas' attribute only applies to variables, data members and tag types"
namespace N alignas(8) {}
namespace A::B alignas(8) {}
