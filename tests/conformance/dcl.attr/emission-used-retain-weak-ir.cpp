// [dcl.attr] GNU `used`, `retain`, `constructor`, `destructor` and `weak`
// on function definitions: `used`, `constructor` and `destructor` keep a
// definition the unit does not use, with its usual linkage (inline:
// `linkonce_odr`, static: internal, a member of an implicit instantiation:
// `linkonce_odr`); `retain` alone does not. `weak` gives `weak` linkage;
// an unused weak inline function is not emitted. The emission query
// answers Always(Retained), Always(Weak) and OnUse (spec/abi.md "Emission
// query").
// The IR is release-specific: pinned to clang 22 here and to clang 19 in its twin
// emission-used-retain-weak-ir-19.cpp.
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
template <class T> struct U {
  [[gnu::used]] int f() { return 1; }
  int g() { return 2; }
};
U<int> u;
[[gnu::used]] inline int ui() { return 3; }
[[gnu::used]] static int st() { return 4; }
__attribute__((constructor)) static void c() {}
__attribute__((destructor)) inline void dd() {}
[[gnu::retain]] static int rt() { return 5; }
[[gnu::retain, gnu::used]] static int rtu() { return 5; }
__attribute__((weak)) inline int wi() { return 6; }
__attribute__((weak)) inline int wu() { return 6; }
int usewu() { return wu(); }
__attribute__((weak)) int ws() { return 7; }
