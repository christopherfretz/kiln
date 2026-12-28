// [module.reach]/3 (WP-5941). The exported declaration of only
// needs three arguments, including at the point of instantiation.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:20 error "no matching function for call to 'missing'"
//@ skip(clang): Clang uses the private default in argument-dependent lookup
//@ module: private_adl_default=Inputs/private-adl-default.cppm
//@ module: private_adl_default_templates=Inputs/private-adl-default-templates.cppm
import private_adl_default;
import private_adl_default_templates;
int use() { return missing(n::S{1}); }
