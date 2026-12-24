// The GNU `noreturn` of explicit specializations of function templates in an
// imported module, also when the importer reads the module's declaration image,
// which forms each specialization again (clang; WP-4505).
//@ module: gnu_explicit_specialization=Inputs/gnu-explicit-specialization.cppm
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ diag: 10:25 warning "non-void function does not return a value"
import gnu_explicit_specialization;
int a() { later<int>(); }
int b() { first<int>(); }
int c() { formed<int>(); }
