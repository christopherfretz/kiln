// [expr.const]: constant-evaluation call-stack notes keep clang's 6-digit `%e`
// floating-point template-argument spelling (`fail_at<1.000000e-01>(0)`),
// rather than the lossless exact-float form used only for entity keys and
// kiln's tool-facing dumps (WP-3883).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 20:15 error "constexpr variable 'a' must be initialized by a constant expression"
//@ diag: 17:12 note "division by zero"
//@ diag: 20:19 note "in call to 'fail_at<1.000000e-01>(0)'"
//@ diag: 21:15 error "constexpr variable 'b' must be initialized by a constant expression"
//@ diag: 17:12 note "division by zero"
//@ diag: 21:19 note "in call to 'fail_at<1.000000e-01>(0)'"

template <auto V>
constexpr int fail_at(int n) {
  return 1 / n;
}

constexpr int a = fail_at<0.1>(0);
constexpr int b = fail_at<0.1f>(0);
