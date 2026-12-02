// WP-3996. Retain the inherited messages through a declaration image.
//@ std: c++20
//@ expect: compile-ok
//@ module: imges=Inputs/img-written-function-specialization.cppm
//@ two-step
//@ strict-diags
//@ diag: 12:21 warning "'old<int>' is deprecated: old path"
//@ diag: 13:3 warning "ignoring return value of function declared with 'nodiscard' attribute: check the result"

import imges;
int use() {
  int n = imges_ns::old(1);
  imges_ns::checked(1);
  return n;
}
