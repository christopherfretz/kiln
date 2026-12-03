#include "class_scope_member_vt_spec.h"

// Declaration only in TU2; TU1 supplies the weak_odr definition without odr-using it.
template <> const int O<char>::I<int>::vt_decl_only<long>;

VtAddrs vt_from_tu2() {
  return {
      &O<char>::I<int>::vt<long>,
      &O<char>::I<int>::ivt<long>,
      &O<char>::I<int>::vt_decl_only<long>,
      &O<char>::I<int>::cwg_vt<long>,
      &O<char>::I<int>::Nn::nvt<long>,
  };
}
