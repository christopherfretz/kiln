// [expr.prim.lambda.capture]/3: in clang 19, a requires-expression's body
// is transparent for the local-lambda capture-default check, so [=] and [&]
// inside a requires-expression in a function body, local lambda
// requires-clause, or namespace-scope lambda trailing requires-clause are
// accepted (clang 22 rejects them; see capture-default-requires-clang22.cpp;
// WP-3953).
//@ requires: clang<22
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

void free_fn() {
  bool b1 = requires { [=] {}; };
  bool b2 = requires { [&] {}; };
  bool b3 = requires { requires requires { [=] {}; }; };
  auto l1 = []<class T>(T) requires requires { [=] {}; } {};
  auto l2 = []<class T>(T) requires requires { [&] {}; } {};
  auto l3 = []<class T> requires requires { [=] {}; } (T) {};
  l1(1);
  l2(1);
  l3(1);
  (void)b1;
  (void)b2;
  (void)b3;
  struct Local {
    static void sm() {
      bool b = requires { [=] {}; };
      (void)b;
    }
  };
  Local::sm();
}

struct S {
  static void sm() {
    bool b = requires { [=] {}; };
    (void)b;
  }
  void mf() {
    auto l1 = []<class T>(T) requires requires { [=] {}; } {};
    auto l2 = []<class T> requires requires { [=] {}; } (T) {};
    l1(1);
    l2(1);
  }
  int dmi = []<class T>(T) requires requires { [=] {}; } { return 1; }(1);
};

auto ns_trail = []<class T>(T) requires requires { [=] {}; } {};
