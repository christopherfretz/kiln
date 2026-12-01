// The clang 19 twin of emission-explicit-instantiation-defaulted-members-ir.cpp (same program; the IR differs between the releases).
// [temp.explicit]/10, /12, [dcl.fct.def.default]/5: an explicit
// instantiation definition does not instantiate a member explicitly
// defaulted on its first declaration (it is not user-provided): clang
// defines `E<int>`'s constructors and destructors `linkonce_odr` where
// they are used (the vtable uses the destructors), while the user-provided
// `m` and `G<int>`'s out-of-line `= default` members are `weak_odr`. The
// emission query answers OnUse(NotUserProvided) and Always(WeakOdr)
// (spec/abi.md "Emission query"). kiln gave all of them `weak_odr`.
//@ std: c++20
//@ expect: ir
//@ requires: clang<22
template <class T> struct E {
  E() = default;
  E(const E &) = default;
  virtual ~E() = default;
  void m() {}
};
template struct E<int>;
template <class T> struct G {
  G();
  ~G();
};
template <class T> G<T>::G() = default;
template <class T> G<T>::~G() = default;
template struct G<int>;
E<int> *use() {
  E<int> *e = new E<int>;
  return new E<int>(*e);
}
