struct O {
  void f() {
#pragma GCC visibility push(hidden)
  }
  void g() {
    struct Loc { static void m(); };
    Loc::m();
  }
  static void decl_in_class();
};
void O::decl_in_class() {}
void later_fn() {}
struct Later { void k(); };
void Later::k() {}
#pragma GCC visibility pop
void after_pop() {}
void use(O &o) { o.f(); o.g(); }
