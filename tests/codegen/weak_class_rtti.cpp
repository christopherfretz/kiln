// Itanium C++ ABI, GNU `weak` on classes (WP-3955): a class with
// `__attribute__((weak))` (on a forward declaration or definition) or any
// transitive base class with it emits `_ZTI` and `_ZTS` as `weak_odr` in a
// comdat, while its `_ZTV` (and `_ZTT`) keep the normal vtable linkage.
// Member fields, enclosing classes, and template arguments do not propagate
// weak RTTI; pointers to weak classes keep `linkonce_odr` RTTI.
struct __attribute__((weak)) L19 {
  virtual void f();
};
void L19::f() {}

struct __attribute__((weak)) WeakInline {
  virtual void f() {}
};
void use_wi() { WeakInline w; }

struct StrongBase {
  virtual void sb();
};
void StrongBase::sb() {}

struct __attribute__((weak)) WeakDerived : StrongBase {
  virtual void wd();
};
void WeakDerived::wd() {}

struct StrongDerived : L19 {
  virtual void sd();
};
void StrongDerived::sd() {}

struct GrandChild : StrongDerived {
  virtual void gc();
};
void GrandChild::gc() {}

struct __attribute__((weak)) WeakVBase {
  virtual void vb();
};
void WeakVBase::vb() {}

struct __attribute__((weak)) WeakWithVBase : virtual WeakVBase {
  virtual void f();
};
void WeakWithVBase::f() {}

template <class T> struct __attribute__((weak)) WeakTpl {
  virtual void f();
};
template <class T> void WeakTpl<T>::f() {}
template struct WeakTpl<int>;

struct __attribute__((weak)) FwdWeak;
struct FwdWeak {
  virtual void f();
};
void FwdWeak::f() {}

struct DefWeak;
struct __attribute__((weak)) DefWeak {
  virtual void f();
};
void DefWeak::f() {}

struct __attribute__((weak)) WeakNonPoly {};
struct NonPolyDerived : WeakNonPoly {};
struct HasWeakField {
  WeakNonPoly m;
  virtual void f();
};
void HasWeakField::f() {}

struct __attribute__((weak)) OuterWeak {
  struct Inner {
    virtual void f();
  };
};
void OuterWeak::Inner::f() {}

struct __attribute__((weak)) WeakExternKey {
  virtual void f();
};

namespace std {
class type_info {};
} // namespace std

const std::type_info &t1() { return typeid(WeakNonPoly); }
const std::type_info &t2() { return typeid(WeakNonPoly *); }
const std::type_info &t3() { return typeid(NonPolyDerived); }
const std::type_info &t4() { return typeid(WeakExternKey); }
