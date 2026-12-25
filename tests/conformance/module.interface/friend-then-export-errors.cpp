// [module.interface]/6: a friend declaration in a class that is not exported
// introduces the function without `export`, so a later `export` is an error, as
// in g++ 16. One in an exported class is no such declaration to any compiler
// (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 accept it; the importers of clang 19 find the function, those of clang 22 do not
//@ diag: 17:12 error "cannot export redeclaration 'g' here since the previous declaration has module linkage"
//@ diag: 16:23 note "previous declaration is here"
//@ diag: 23:12 error "cannot export redeclaration 'k' here since the previous declaration has module linkage"
//@ diag: 22:24 note "previous declaration is here"
//@ args: -x c++-module
export module m;
export struct E {};
struct C { friend int g(E); };
export int g(E);
export struct D { friend int h(E); };
export int h(E);
// Two friends: the note is at the last declaration.
struct C1 { friend int k(E); };
struct C2 { friend int k(E); };
export int k(E);
