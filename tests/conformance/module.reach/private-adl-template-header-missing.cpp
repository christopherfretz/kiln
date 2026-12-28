// [module.reach]/3 (WP-5941). The exported declaration of only
// needs three arguments, including at the point of instantiation.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 10:46 error "no matching function for call to 'only'"
//@ skip(clang): Clang uses the private default in argument-dependent lookup
//@ module: private_adl_header=Inputs/private-adl-header.cppm
#include "Inputs/private-adl.h"
import private_adl_header;
template <class T> int missing(T s) { return only(s, 0); }
int use() { return missing(n::S{1}); }
