// [module.interface], GNU `weak` on classes (WP-3955): a module interface unit
// emits `_ZTI` and `_ZTS` of exported, non-exported, and derived-from-weak
// classes as `weak_odr` in a comdat, while `_ZTV` remains strong.
//@ min-oracle: 22
export module mod_weak_rtti_iface;

export struct __attribute__((weak)) ExpWeak {
  virtual void f();
};
void ExpWeak::f() {}

struct __attribute__((weak)) IntWeak {
  virtual void f();
};
void IntWeak::f() {}

export struct ExpStrongFromWeak : ExpWeak {
  virtual void g();
};
void ExpStrongFromWeak::g() {}
