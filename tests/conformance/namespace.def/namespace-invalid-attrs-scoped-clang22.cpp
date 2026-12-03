// [namespace.def]/1 (WP-4169): clang 22 prints C++11 scoped attribute names
// with their normalized scope when dropping invalid namespace attributes.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 13:13 warning "'gnu::unused' attribute only applies to variables, value declarations, non-static data members, types, enums, enumerators, labels, non-static data members, Objective-C methods, functions, and function pointers"
//@ diag: 14:13 warning "'gnu::weak' attribute only applies to variables, functions, and classes"
//@ diag: 15:13 warning "'gnu::packed' attribute ignored"
//@ diag: 16:13 warning "'clang::noinline' attribute only applies to functions and statements"
//@ diag: 17:13 warning "'clang::no_destroy' attribute only applies to variables"
//@ diag: 18:13 warning "'clang::always_inline' attribute only applies to functions and statements"
struct S;
namespace [[gnu::unused]] s1 { int a; }
namespace [[gnu::weak]] s2 { int a; }
namespace [[gnu::packed]] s3 { int a; }
namespace [[clang::noinline]] s4 { int a; }
namespace [[clang::no_destroy]] s5 { int a; }
namespace [[clang::always_inline]] s6 { int a; }
