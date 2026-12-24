// [dcl.link]/6, [temp.res.general]/6: a block-scope declaration in a template
// that redeclares an inline namespace's extern "C" function or variable with
// another type, after a block declared that first. It is an error where the
// template is defined, also of one that is never instantiated (no diagnostic
// required). WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang rejects each one where it is instantiated, and accepts a template that never is
//@ diag: 16:37 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 14:87 note "previous declaration is here"
//@ diag: 17:44 error "redeclaration of 'v' with a different type: 'long' vs 'int'"
//@ diag: 14:95 note "previous declaration is here"
namespace a {
inline namespace i { extern "C" void f() { int h(int); extern int v; } extern "C" int h(int), v; }

template <class T> long g(T) { long h(int); return h(1); }
template <class T> long k(T) { extern long v; return v; }
template long k(int);
}
