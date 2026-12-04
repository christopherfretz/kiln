// [cpp.pragma], [class.mem.general]/7: diagnostic timing and ordering for
// deferred pragmas in complete-class contexts (WP-4062).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ std: c++20
//@ diag: 20:13 error "#pragma visibility pop with no matching #pragma visibility push"
//@ diag: 29:9 warning "#pragma pack(pop, ...) failed: stack empty"
//@ diag: 43:14 error "this pragma cannot appear in struct declaration"
//@ diag: 39:14 error "'#pragma fp_contract' can only appear at file scope or at th"
//@ diag: 51:9 error "'#pragma float_control push/pop' can only appear at file or"

// 1. Visibility push in member body is deferred, so pop in class body fails.
struct VisOrder {
  void f() {
#pragma GCC visibility push(hidden)
  }
  // Pop happens before f() is late-parsed:
  // (error at line 20)
#pragma GCC visibility pop
};
#pragma GCC visibility pop

// 2. Pack push in member body is deferred, so pop in class body warns empty.
struct PackOrder {
  void f() {
#pragma pack(push, 2)
  }
#pragma pack(pop)
};
#pragma pack(pop)

// 3. Misplaced FP pragma in sibling struct is diagnosed BEFORE misplaced FP
//    pragma in earlier member function body.
struct FpOrder {
  float f(float a, float b, float c) {
    int x = 1;
    (void)x;
#pragma STDC FP_CONTRACT OFF
    return a * b + c;
  }
  struct Bad {
#pragma STDC FP_CONTRACT OFF
    int y;
  };
};

// 4. float_control(push) inside member body is diagnosed in compound scope.
struct FloatCtrl {
  void f() {
#pragma float_control(push)
  }
};

// 5. clang fp eval_method inside member body does not block __FLT_EVAL_METHOD__
//    in the enclosing class body.
struct EvalMethodO {
  void f() {
#pragma clang fp eval_method(double)
  }
  static constexpr int m = __FLT_EVAL_METHOD__;
};
static_assert(EvalMethodO::m == 0);
