#include "class_scope_nested_static_member.h"

// Declaration only in TU2; TU1 supplies the weak_odr definition without odr-using it.
const int O<char>::I<int>::Nn::cx_tu1_only;

NnAddrs from_tu2() {
  return {
      &O<char>::I<int>::Nn::x_decl,
      &O<char>::I<int>::Nn::z_no_inclass,
      &O<char>::I<int>::Nn::cx_def,
      &O<char>::I<int>::Nn::icx_def,
      &O<char>::I<int>::Nn::cx_tu1_only,
      O<char>::I<int>::Nn::y_decl,
  };
}
