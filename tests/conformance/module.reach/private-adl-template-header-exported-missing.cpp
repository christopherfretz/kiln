// [module.reach]/3 (WP-5941). The exported declaration of only
// needs three arguments, including at the point of instantiation.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 12:20 error "no matching function for call to 'missing'"
//@ skip(clang): Clang uses the private default in argument-dependent lookup
//@ module: private_adl_header=Inputs/private-adl-header.cppm
//@ module: private_adl_header_templates=Inputs/private-adl-header-templates.cppm
#include "Inputs/private-adl.h"
import private_adl_header;
import private_adl_header_templates;
int use() { return missing(n::S{1}); }
