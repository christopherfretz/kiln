// [dcl.attr.deprecated]/4, [temp.inst] (WP-4835): instantiating a class
// template copies `[[deprecated]]` attributes onto its member typedefs and
// alias-declarations, so direct naming warns at both clang 19 and clang 22
// unless suppressed by a deprecated context.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ diag: 22:11 warning "'Y' is deprecated: bx"
//@ diag: 18:13 note "'Y' has been explicitly marked deprecated here"
//@ diag: 23:11 warning "'Z' is deprecated: bz"
//@ diag: 19:17 note "'Z' has been explicitly marked deprecated here"
//@ diag: 26:13 warning "'Y' is deprecated: bx"
//@ diag: 18:13 note "'Y' has been explicitly marked deprecated here"
//@ diag: 27:13 warning "'Z' is deprecated: bz"
//@ diag: 19:17 note "'Z' has been explicitly marked deprecated here"
template<class U>
struct Box {
  using Y [[deprecated("bx")]] = U;
  typedef U Z [[deprecated("bz")]];
};

Box<int>::Y y1;
Box<int>::Z z1;

struct Holder {
  Box<int>::Y m1;
  Box<int>::Z m2;
  [[deprecated("dm")]] Box<int>::Y dm1;
  [[deprecated("dm")]] Box<int>::Z dm2;
};

[[deprecated("dv")]] Box<int>::Y dy;
[[deprecated("dv")]] Box<int>::Z dz;
struct [[deprecated("ds")]] DepHolder {
  Box<int>::Y m1;
  Box<int>::Z m2;
};
