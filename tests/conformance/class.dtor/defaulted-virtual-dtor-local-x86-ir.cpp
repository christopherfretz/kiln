// [expr.const]/7, [class.dtor]/9 (C++20, x86_64): an in-class defaulted
// virtual destructor is implicitly constexpr, so a local object has constant
// destruction and emits no destructor call on x86_64 as well; non-constexpr
// and virtual-call-on-non-const destructors still emit calls. WP-3940.
//@ expect: ir
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu

struct S {
  virtual ~S() = default;
};
struct Su {
  virtual ~Su() {}
};
struct Derived : S {
  ~Derived() = default;
};
struct VCall {
  constexpr virtual int g() const { return 1; }
  constexpr virtual ~VCall() { g(); }
};

void local_defaulted() { S s; }
void local_user_empty() { Su s; }
void local_derived() { Derived d; }
void local_vcall_nc() { VCall x; }
void local_vcall_c() { const VCall x; }
void explicit_ptr() {
  S s;
  S *p = &s;
  p->~S();
}
