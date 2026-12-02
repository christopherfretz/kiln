// [class.virtual], Itanium C++ ABI §5.2.3: a virtual function declared
// without `inline` in its class is the key function even when its
// definition is a later `inline` one (on the generic Itanium and AArch64
// ABIs; clang `canKeyFunctionBeInline`). clang 19 and 22 emit it and the
// class's tables (`linkonce_odr`) where it is defined, used or not (clang
// `DeclMustBeEmitted`): `L12::f` and `_ZTV3L12`, and `L13::f` before
// `use13`. kiln emits neither for L12 and emits L13's only where used.
// Found while writing the WP-3867 case tests/codegen/module_class_impl_key.cpp.
//@ std: c++20
//@ expect: ir
//@ xfail(kiln): WP-3867 follow-up, kiln does not emit an inline key function defined out of its class, or its vtable, unless used
struct L12 {
  virtual void f();
};
inline void L12::f() {}
struct L13 {
  virtual void f();
};
inline void L13::f() {}
void use13() { L13 l; }
