// [expr.prim.lambda.capture]/3: in clang 22, a requires-expression's body
// is not a function scope, so a capture-default [=] or [&] inside one is
// rejected unless 'this' is capturable (unlike clang 19; see
// capture-default-requires-clang19.cpp; WP-3953).
//@ requires: clang>=22
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 23:25 error "non-local lambda expression cannot have a capture-default"
//@ diag: 24:25 error "non-local lambda expression cannot have a capture-default"
//@ diag: 25:45 error "non-local lambda expression cannot have a capture-default"
//@ diag: 26:49 error "non-local lambda expression cannot have a capture-default"
//@ diag: 27:49 error "non-local lambda expression cannot have a capture-default"
//@ diag: 28:46 error "non-local lambda expression cannot have a capture-default"
//@ diag: 34:28 error "non-local lambda expression cannot have a capture-default"
//@ diag: 42:26 error "non-local lambda expression cannot have a capture-default"
//@ diag: 46:51 error "non-local lambda expression cannot have a capture-default"
//@ diag: 47:48 error "non-local lambda expression cannot have a capture-default"
//@ diag: 49:49 error "non-local lambda expression cannot have a capture-default"
//@ diag: 52:53 error "non-local lambda expression cannot have a capture-default"

void free_fn() {
  bool b1 = requires { [=] {}; };
  bool b2 = requires { [&] {}; };
  bool b3 = requires { requires requires { [=] {}; }; };
  auto l1 = []<class T>(T) requires requires { [=] {}; } {};
  auto l2 = []<class T>(T) requires requires { [&] {}; } {};
  auto l3 = []<class T> requires requires { [=] {}; } (T) {};
  (void)b1;
  (void)b2;
  (void)b3;
  struct Local {
    static void sm() {
      bool b = requires { [=] {}; };
      (void)b;
    }
  };
}

struct S {
  static void sm() {
    bool b = requires { [=] {}; };
    (void)b;
  }
  void mf() {
    auto l1 = []<class T>(T) requires requires { [=] {}; } {};
    auto l2 = []<class T> requires requires { [=] {}; } (T) {};
  }
  int dmi = []<class T>(T) requires requires { [=] {}; } { return 1; }(1);
};

auto ns_trail = []<class T>(T) requires requires { [=] {}; } {};
