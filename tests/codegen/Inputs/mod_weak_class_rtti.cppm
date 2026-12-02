// Module interface for `module_weak_class_rtti.cpp` (WP-3955).
export module mod_weak_class_rtti;

export struct __attribute__((weak)) ExpWeak {
  virtual void f();
};
void ExpWeak::f() {}

export struct __attribute__((weak)) ExpWeakKeyElsewhere {
  virtual void f();
};

export struct __attribute__((weak)) ExpWeakNonPoly {};
