// [expr.const]/7, [class.dtor]/9 (C++23): a local object with a defaulted
// virtual destructor has constant destruction and emits no destructor call.
// WP-3940.
//@ expect: ir
//@ std: c++23

struct S {
  virtual ~S() = default;
};
struct Derived : S {
  ~Derived() = default;
};
struct Su {
  virtual ~Su() {}
};

void local_defaulted() { S s; }
void local_derived() { Derived d; }
void local_user_empty() { Su s; }
