// The clang 19 twin of emission-extern-template-defaulted-ctor-ir.cpp (same program; the IR differs between the releases).
// [temp.explicit]/12, [dcl.fct.def.default]/5: `S() = default` on its first
// declaration is not user-provided; it is defined where odr-used
// (`linkonce_odr` here, as clang), even under `extern template struct
// S<int>`, which leaves the user-declared `f` to the explicit instantiation
// definition elsewhere. The emission query answers OnUse(NotUserProvided)
// for `S()` and Elsewhere(ExplicitInstDeclaration) for `f` (spec/abi.md
// "Emission query").
//@ std: c++20
//@ expect: ir
//@ requires: clang<22
struct M { M(); };
template <class T> struct S {
  S() = default;
  M m;
  void f();
};
extern template struct S<int>;
void use() {
  S<int> s;
  s.f();
}
