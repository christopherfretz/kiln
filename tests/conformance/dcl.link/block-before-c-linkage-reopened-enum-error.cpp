//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): Clang accepts the enumerator in the later opening
//@ xfail(kiln): WP-6832, the conflicting enumerator is accepted in the later opening
//@ strict-diags
//@ diag: 10:22 error "redefinition of 'h'"
//@ diag: 9:30 note "previous definition is here"
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h; }
namespace a { enum { h }; }
