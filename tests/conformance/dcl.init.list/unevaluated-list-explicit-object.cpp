// [expr.const]/21-22: an explicit object member function called by an
// element of a braced-init-list in an unevaluated operand is needed for
// constant evaluation (WP-5599).
//@ expect: compile-fail
//@ std: c++23
//@ diag: 7:74 error "static assertion failed due to requirement 'sizeof(Ov) == 99'"
struct Ov { template <class S> constexpr int m(this S &) { static_assert(sizeof(S) == 99); return 1; } };
Ov o;
decltype(int{o.m()}) *q;
