// [dcl.constexpr]: recover a static data member declared consteval as constexpr.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:3 error "consteval can only be used in function declarations"
//@ diag: 14:3 error "consteval can only be used in function declarations"
//@ diag: 15:3 error "consteval can only be used in function declarations"
//@ diag: 15:24 error "constexpr variable 'nonconstant' must be initialized by a constant expression"
//@ diag: 15:38 note "non-constexpr function 'init' cannot be used in a constant expression"
//@ diag: 11:5 note "declared here"
int init();
struct S {
  consteval static int m = 1;
  consteval static int n;
  consteval static int nonconstant = init();
  static_assert(m == 1);
  static_assert(__is_same(decltype(m), int));
  static_assert(__is_same(decltype(n), int));
  static consteval int ok() { return 0; }
};
