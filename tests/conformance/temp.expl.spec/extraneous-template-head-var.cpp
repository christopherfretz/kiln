// [temp.expl.spec]/1: control for WP-3939. A genuinely extraneous
// `template<>` before a plain variable or non-template class still diagnoses
// as in clang.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 9:1 error "extraneous 'template<>' in declaration of variable 'k'"
//@ diag: 10:1 error "extraneous 'template<>' in declaration of struct 'Plain'"
template<> int k;
template<> struct Plain {};
