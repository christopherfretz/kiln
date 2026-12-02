// GNU `weak` on classes under `-fno-rtti` (WP-3955): exception-handling
// `type_info` stays `linkonce_odr` in a comdat, matching clang 19 and 22.
//@ args: -fno-rtti
struct __attribute__((weak)) L19 {
  virtual void f();
};
void L19::f() {}
void throw_it() { throw L19(); }
