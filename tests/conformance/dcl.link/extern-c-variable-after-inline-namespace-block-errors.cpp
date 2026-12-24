// [dcl.link]/6, [basic.link]/11: a block-scope declaration with another type
// than the namespace's extern "C" variable is an error, also when a block of an
// inline namespace declared the variable first, in the same part of the
// namespace and in a later one. WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang accepts the second one, as a variable of its own
//@ diag: 13:56 error "redeclaration of 'h' with a different type: 'long' vs 'int'"
//@ diag: 13:30 note "previous declaration is here"
//@ diag: 14:38 error "redeclaration of 'h' with a different type: 'long' vs 'int'"
//@ diag: 13:30 note "previous declaration is here"
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h; long g() { extern long h; return h; } }
namespace a { long k() { extern long h; return h; } }
