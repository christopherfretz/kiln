// [class.virtual], GNU `weak` on classes (WP-3955): `_ZTI` and `_ZTS` of a
// `__attribute__((weak))` class (or any class transitively deriving from one)
// are emitted `weak_odr` with comdat while `_ZTV` keeps normal vtable linkage.
//@ expect: ir
//@ std: c++20
struct __attribute__((weak)) L19 {
  virtual void f();
};
void L19::f() {}

struct StrongDerived : L19 {
  virtual void sd();
};
void StrongDerived::sd() {}

struct __attribute__((weak)) WeakInline {
  virtual void f() {}
};
void use_wi() { WeakInline w; }

struct __attribute__((weak)) WeakNonPoly {};
namespace std {
class type_info {};
} // namespace std
const std::type_info &t1() { return typeid(WeakNonPoly); }
const std::type_info &t2() { return typeid(WeakNonPoly *); }
