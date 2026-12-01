// [class.dtor], [stmt.dcl]: from C++20 on, clang 19 and 22 emit no
// destructor call at the end of a local's lifetime when the class's
// destructor is virtual and defaulted on its first declaration (no
// fields, no bases: the body is trivial); `K` with a user-provided `{}`
// is still destroyed by a call. kiln calls `_ZN1FD2Ev` for `f` (it
// matches clang under -std=c++17). Found while writing the WP-3867 IR
// test emission-explicit-instantiation-defaulted-members-ir.cpp.
//@ std: c++20
//@ expect: ir
//@ xfail(kiln): WP-3867 follow-up, kiln calls a defaulted virtual destructor with a trivial body for a C++20 local where clang emits no call
struct F {
  virtual ~F() = default;
};
struct K {
  virtual ~K() {}
};
void use() {
  F f;
  K k;
}
