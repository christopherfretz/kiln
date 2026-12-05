// [expr.const] (WP-4374 r3 q18): once a forward-declared reference is defined,
// a cached `false` result from `__builtin_constant_p(rb.f())` must NOT persist:
// `static_assert(!g())` must fail.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 19:15 error "static assertion failed due to requirement '!g()'"
struct B {
  constexpr virtual int f() const { return 1; }
};
struct D : B {
  constexpr int f() const override { return 2; }
};
extern const B &rb;
constexpr bool g() { return __builtin_constant_p(rb.f()); }
static_assert(!g());
constexpr D d{};
constexpr const B &rb = d;
static_assert(!g());
