// [basic.link]/11, [module.unit]/7: a module implementation unit's friend and
// variable conflict with a block-scope declaration in the interface unit,
// exported or not; an unqualified friend does not conflict with one in the
// interface unit's global module fragment (as clang). WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_i=Inputs/block-extern-friend-impl.cppm
//@ strict-diags
//@ diag: 12:23 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 13:5 error "redefinition of 'v' with a different type: 'int' vs 'long'"
module be_i;
struct S { friend int h(int); friend int fragment(int); };
int v;
