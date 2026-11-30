// [module.unit]/1: an alignment-specifier cannot appear before a module-name
// in a module-declaration.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 7:15 error "an attribute list cannot appear here"
export module alignas(8) M;
