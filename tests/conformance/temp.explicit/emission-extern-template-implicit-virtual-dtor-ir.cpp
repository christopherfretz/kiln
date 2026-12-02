// [temp.explicit]/12, [class.dtor]/7, [basic.def.odr]: under `extern template
// struct TM<int>` the vtable of `TM<int>` (which has a base with a virtual
// destructor, so its implicitly declared destructor is virtual) is defined by
// the explicit instantiation definition in another unit and only referenced
// here, while the implicitly declared constructor and virtual destructor are
// inline and defined here (`linkonce_odr`), not suppressed by the explicit
// instantiation declaration. The emission query answers
// Elsewhere(ExplicitInstDeclaration) for the vtable and `h`, and
// OnUse(NotUserProvided) for the special members (spec/abi.md "Emission
// query"; crates/kiln_codegen/tests/emission_shapes.rs).
// The IR is release-specific: pinned to clang 22 here and to clang 19 in its twin
// emission-extern-template-implicit-virtual-dtor-ir-19.cpp.
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
struct Base { virtual ~Base(); };
template <class T> struct TM : Base { void h(); };
extern template struct TM<int>;
void use() {
  TM<int> t;
  t.h();
}
