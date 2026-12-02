// [stmt.expand], [basic.def.odr]/5, [expr.prim.lambda.capture]/7-8: actual
// odr-uses of a `constexpr` expansion variable `I` (taking its address,
// binding a reference, returning by reference) and uses of non-constexpr
// locals (`int J = I;`, non-constexpr `template for (int I : {...})`,
// runtime `const int k = x + I;`) in a generic lambda without a
// capture-default must still diagnose implicit-capture errors (WP-4011).
//@ expect: compile-fail
//@ std: c++26
//@ strict-diags
//@ oracle: gcc
//@ requires: clang>=23
//@ diag: 71:30 error "variable 'I' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 71:20 note "while substituting into a lambda expression here"
//@ diag: 70:31 note "'I' declared here"
//@ diag: 71:11 note "lambda expression begins here"
//@ diag: 71:12 note "capture 'I' by value"
//@ diag: 71:12 note "capture 'I' by reference"
//@ diag: 71:12 note "default capture by value"
//@ diag: 71:12 note "default capture by reference"
//@ diag: 78:38 error "variable 'I' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 78:19 note "while substituting into a lambda expression here"
//@ diag: 77:31 note "'I' declared here"
//@ diag: 78:10 note "lambda expression begins here"
//@ diag: 78:11 note "capture 'I' by value"
//@ diag: 78:11 note "capture 'I' by reference"
//@ diag: 78:11 note "default capture by value"
//@ diag: 78:11 note "default capture by reference"
//@ diag: 86:28 error "variable 'J' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 85:9 note "'J' declared here"
//@ diag: 86:10 note "lambda expression begins here"
//@ diag: 86:11 note "capture 'J' by value"
//@ diag: 86:11 note "capture 'J' by reference"
//@ diag: 86:11 note "default capture by value"
//@ diag: 86:11 note "default capture by reference"
//@ diag: 94:28 error "variable 'I' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 93:21 note "'I' declared here"
//@ diag: 94:10 note "lambda expression begins here"
//@ diag: 94:11 note "capture 'I' by value"
//@ diag: 94:11 note "capture 'I' by reference"
//@ diag: 94:11 note "default capture by value"
//@ diag: 94:11 note "default capture by reference"
//@ diag: 101:43 error "variable 'I' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 101:34 note "while substituting into a lambda expression here"
//@ diag: 100:31 note "'I' declared here"
//@ diag: 101:10 note "lambda expression begins here"
//@ diag: 101:11 note "capture 'I' by value"
//@ diag: 101:11 note "capture 'I' by reference"
//@ diag: 101:11 note "default capture by value"
//@ diag: 101:11 note "default capture by reference"
//@ diag: 108:47 warning "reference to stack memory associated with local variable 'I' returned"
//@ diag: 108:10 note "in instantiation of function template specialization 'neg_decltype_auto_paren()::("
//@ diag: 108:47 error "variable 'I' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 107:31 note "'I' declared here"
//@ diag: 108:10 note "lambda expression begins here"
//@ diag: 108:10 note "capture 'I' by value"
//@ diag: 108:10 note "capture 'I' by reference"
//@ diag: 108:11 note "default capture by value"
//@ diag: 108:11 note "default capture by reference"
//@ diag: 116:28 error "variable 'k' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 116:19 note "while substituting into a lambda expression here"
//@ diag: 115:15 note "'k' declared here"
//@ diag: 116:10 note "lambda expression begins here"
//@ diag: 116:11 note "capture 'k' by value"
//@ diag: 116:11 note "capture 'k' by reference"
//@ diag: 116:11 note "default capture by value"
//@ diag: 116:11 note "default capture by reference"

int neg_addr() {
  int r = 0;
  template for (constexpr int I : {5})
    r += *[](auto) { return &I; }(0);
  return r;
}

int neg_ref_local() {
  int r = 0;
  template for (constexpr int I : {5})
    r += [](auto) { const int& ref = I; return ref; }(0);
  return r;
}

int neg_non_constexpr_local() {
  int r = 0;
  template for (constexpr int I : {5}) {
    int J = I;
    r += [](auto) { return J; }(0);
  }
  return r;
}

int neg_non_constexpr_expansion_var() {
  int r = 0;
  template for (int I : {5})
    r += [](auto) { return I; }(0);
  return r;
}

int neg_ref_return() {
  int r = 0;
  template for (constexpr int I : {5})
    r += [](auto) -> const auto& { return I; }(0);
  return r;
}

int neg_decltype_auto_paren() {
  int r = 0;
  template for (constexpr int I : {5})
    r += [](auto) -> decltype(auto) { return (I); }(0);
  return r;
}

int neg_runtime_const(int x) {
  int r = 0;
  template for (constexpr int I : {5}) {
    const int k = x + I;
    r += [](auto) { return k; }(0);
  }
  return r;
}
