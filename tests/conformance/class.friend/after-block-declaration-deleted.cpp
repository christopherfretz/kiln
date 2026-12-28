// [dcl.fct.def.delete]/4: a deleted definition is the first declaration of its
// function, so a friend is not one after an earlier declaration, at namespace
// scope or at block scope ([basic.link]/8). clang accepts the friend of a
// class that is no template in both places, and rejects the one a class
// template's instantiation makes (WP-5751).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang accepts a deleted friend after an earlier declaration
//@ diag: 18:58 error "deleted definition must be first declaration"
//@ diag: 18:19 note "previous declaration is here"
//@ diag: 19:71 error "deleted definition must be first declaration"
//@ diag: 19:30 note "previous declaration is here"
//@ diag: 20:81 error "deleted definition must be first declaration"
//@ diag: 20:106 note "in instantiation of template class 'c::S<int>' requested here"
//@ diag: 20:30 note "previous declaration is here"

namespace a { int h(int); struct S { friend int h(int) = delete; }; }
namespace b { void f() { int h(int); } struct S { friend int h(int) = delete; }; }
namespace c { void f() { int h(int); } template <class T> struct S { friend int h(T) = delete; }; S<int> s; }
