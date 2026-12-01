// [expr.const], [utility.syn] (std::move, std::forward, std::as_const),
// spec/oven.md "Register locals": the operand of std::move and its kin is
// scanned in the call's own context, so `std::move(++p)`, `std::move(p +=
// 1)`, `std::move(p = q)`, `std::move((a, p))` and `std::move(++(p))` keep
// `p` a register local, and the call designates that local (kiln failed
// the evaluation with "the address of a register value was taken";
// libstdc++'s ranges::unique_copy returns `std::move(++__result)`;
// WP-3845). Forms the scan does not look through (a conditional, `*p`,
// `a[i]`) put their operands in memory. Every evaluation of a q_ function
// allocates no abstract memory.
//@ std: c++26
//@ strict-diags
//@ oven: 82 bytes<=0
//@ oven: 83 bytes<=0
//@ oven: 84 bytes<=0
//@ oven: 85 bytes<=0
//@ oven: 86 bytes<=0
//@ oven: 87 bytes<=0
//@ oven: 88 bytes<=0
//@ oven: 89 bytes<=0
//@ oven: 90 bytes<=0
//@ oven: 91 bytes<=0
//@ oven: 92 bytes<=0
//@ oven: 93 bytes<=0
#include <utility>
constexpr int arr[4] = {10, 20, 30, 40};
constexpr int q_pre_inc(const int *p) {
  const int *q = std::move(++p);
  return *q + int(q - p);
}
constexpr int q_pre_inc_parens(const int *p) {
  const int *q = std::move((++p));
  return *q;
}
constexpr int q_inner_parens(const int *p) {
  const int *q = std::move(++(p));
  return *q;
}
constexpr int q_pre_dec(int a) { return std::move(--a); }
constexpr int q_plus_eq(const int *p) {
  const int *q = std::move(p += 2);
  return *q + *p;
}
constexpr int q_assign(const int *p, const int *r) {
  const int *q = std::move(p = r);
  return *q;
}
constexpr int q_comma(int a, int b) { return std::move((void(a), b)); }
constexpr int q_nested(int a) { return std::move(std::move(++a)); }
constexpr int q_as_const(int a) { return std::as_const(++a); }
constexpr int q_forward(int a) {
  ++std::forward<int &>(++a);
  std::forward<int &>(a += 1) *= 2;
  return a;
}
constexpr int q_discarded(int a) {
  (void)std::move(++a);
  static_cast<void>(std::move(a += 2));
  return a;
}
constexpr int q_ext(int a) { return std::move(__extension__(++a)); }
constexpr int m_cond(bool c, int a, int b) { return std::move(c ? a : b); }
constexpr int m_deref(const int *p) { return std::move(*p); }
constexpr int m_subscript(int i) {
  int a[3] = {4, 5, 6};
  return std::move(a[i]);
}
constexpr int m_out(int *out, int v) {
  *out = v;
  int *r = std::move(++out);
  return int(r - out);
}
constexpr int unique_copy_shape() {
  int in[3] = {1, 2, 3}, out[3] = {};
  return m_out(out, in[0]) + m_out(out + 1, in[1]) + out[0] + out[1];
}

static_assert(m_cond(true, 1, 2) == 1);
static_assert(m_deref(arr + 1) == 20);
static_assert(m_subscript(2) == 6);
static_assert(unique_copy_shape() == 3);
static_assert(q_pre_inc(arr) == 20);
static_assert(q_pre_inc_parens(arr) == 20);
static_assert(q_inner_parens(arr) == 20);
static_assert(q_pre_dec(5) == 4);
static_assert(q_plus_eq(arr) == 60);
static_assert(q_assign(arr, arr + 3) == 40);
static_assert(q_comma(1, 2) == 2);
static_assert(q_nested(1) == 2);
static_assert(q_as_const(1) == 2);
static_assert(q_forward(1) == 8);
static_assert(q_discarded(1) == 4);
static_assert(q_ext(1) == 2);
int main() {}
