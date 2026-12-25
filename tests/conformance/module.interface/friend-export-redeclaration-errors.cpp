// [module.interface]/6: an entity introduced without `export` shall not be
// exported by a later redeclaration. A friend declaration in an exported class
// is not such a redeclaration (WP-6408); these are.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 15:12 error "cannot export redeclaration 'f' here since the previous declaration has module linkage"
//@ diag: 13:5 note "previous declaration is here"
//@ diag: 18:15 error "cannot export redeclaration 'S' here since the previous declaration has module linkage"
//@ diag: 16:8 note "previous declaration is here"
//@ args: -x c++-module
export module m;
int f(int);
export struct C { friend int f(int); };
export int f(int);
struct S;
export struct D { friend struct S; };
export struct S {};
