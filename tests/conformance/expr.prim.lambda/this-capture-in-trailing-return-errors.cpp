// [expr.prim.lambda.capture]/7, WP-3974: a nested lambda in a trailing return type reaches this
// through the outer lambda, which may disallow implicit capture.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ args: -Wdeprecated-this-capture
//@ diag: 12:44 error "'this' cannot be implicitly captured in this context"
//@ diag: 12:15 note "explicitly capture 'this'"
struct S {
  int m;
  void f() {
    auto q = []() -> decltype([=] { return m; }()) { return 0; };
  }
};
