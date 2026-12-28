//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): Clang declares a separate variable a::h in g
//@ xfail(kiln): WP-6832, the conflicting type is accepted in the later opening
//@ strict-diags
//@ diag: 10:37 error "redeclaration of 'h' with a different type: 'long' vs 'int'"
//@ diag: 9:30 note "previous declaration is here"
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h; }
namespace a { int g() { extern long h; return h; } }
