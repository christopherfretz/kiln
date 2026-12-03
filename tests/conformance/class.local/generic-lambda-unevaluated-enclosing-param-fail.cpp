// [class.local]/1, [basic.def.odr]: negative control for
// generic-lambda-unevaluated-enclosing-param-run.cpp — an evaluated odr-use
// of an enclosing generic lambda's parameter inside a local class member
// remains an error (including on-demand `constexpr` members and class-body
// `static constexpr` lambdas) (WP-4097).
//@ expect: compile-fail
//@ std: c++23
//@ diag: 16:22 error "reference to local variable 't' declared in enclosing lambda expression"
//@ diag: 14:19 note "'t' declared here"
//@ diag: 24:32 error "reference to local variable 't' declared in enclosing lambda expression"
//@ diag: 21:19 note "'t' declared here"
//@ diag: 32:24 error "reference to local variable 't' declared in enclosing lambda expression"
//@ diag: 30:38 note "'t' declared here"
auto g1 = [](auto t) {
  struct L {
    int m() { return t; }
  };
  return L{}.m();
};

auto g2 = [](auto t) {
  struct L {
    int a() { return b(); }
    constexpr int b() { return t; }
  };
  return L{}.a();
};

struct S {
  static constexpr auto g3 = [](auto t) {
    struct L {
      int m() { return t; }
    };
    return L{}.m();
  };
};

int use() { return g1(1) + g2(1) + S::g3(1); }
