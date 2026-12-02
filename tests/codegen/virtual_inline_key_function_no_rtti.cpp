// Itanium C++ ABI §5.2.3 (WP-3951): an out-of-class `inline` key function
// and its `linkonce_odr` vtable are emitted even when unused under `-fno-rtti`
// (with a null RTTI slot).
//@ args: -fno-rtti
struct OutInlineNoRtti {
  virtual void f();
  virtual void g() {}
};
inline void OutInlineNoRtti::f() {}

struct InClassNoRtti {
  virtual void f() {}
};
