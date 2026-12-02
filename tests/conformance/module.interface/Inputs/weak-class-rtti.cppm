// Module interface for `weak-class-rtti-run.cpp` (WP-3955).
export module weakrtti;

export struct __attribute__((weak)) ExpWeak {
  virtual int f();
};
int ExpWeak::f() { return 19; }

struct __attribute__((weak)) IntWeak {
  virtual int f();
};
int IntWeak::f() { return 23; }

export struct ExpDerived : ExpWeak {
  int f() override;
};
int ExpDerived::f() { return 29; }

export struct __attribute__((weak)) ExpWeakNonPoly {
  int v = 31;
};

export int call_int_weak() {
  IntWeak w;
  return w.f();
}
