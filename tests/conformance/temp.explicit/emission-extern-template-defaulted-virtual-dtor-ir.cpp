// [temp.explicit]/12, [dcl.fct.def.default]/5: under `extern template struct
// TM<int>` a destructor explicitly defaulted on its first declaration
// (`virtual ~TM() = default`) is not provided by the explicit instantiation
// definition, so it is defined here (`linkonce_odr`) where it is odr-used,
// while the vtable of `TM<int>` stays external. The emission query answers
// OnUse(NotUserProvided) for `~TM` and Elsewhere(ExplicitInstDeclaration) for
// the vtable (spec/abi.md "Emission query").
// The IR is release-specific: pinned to clang 22 here and to clang 19 in its twin
// emission-extern-template-defaulted-virtual-dtor-ir-19.cpp.
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
struct Base { virtual ~Base(); };
template <class T> struct TM : Base {
  virtual ~TM() = default;
  void h();
};
extern template struct TM<int>;
void use() {
  TM<int> t;
  t.h();
}
