// [module.interface], GNU `weak` on classes (WP-3955): an importer of a module
// preserves `__attribute__((weak))` on imported classes, emitting `_ZTI`/`_ZTS`
// as `weak_odr` with comdat both for `typeid(ExpWeakNonPoly)` and for a local
// class deriving from an imported weak base class.
//@ min-oracle: 22
//@ module: mod_weak_class_rtti=Inputs/mod_weak_class_rtti.cppm
import mod_weak_class_rtti;

struct ImpDerived : ExpWeakKeyElsewhere {
  virtual void g();
};
void ImpDerived::g() {}

namespace std {
class type_info {};
} // namespace std

const std::type_info &ti() { return typeid(ExpWeakNonPoly); }
