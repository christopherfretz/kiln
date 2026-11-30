// [over.match.oper]/3.2, [expr.await]/3.3 (WP-3791): for every overloadable
// operator except `=`, `[]`, `()` and `->`, non-member candidates found by ADL
// through a derived operand's namespace compete with member candidates on a
// base class and can win overload resolution.
//@ std: c++20
//@ expect: run
#include <type_traits>

namespace std {
template <class R, class... A> struct coroutine_traits {
  using promise_type = typename R::promise_type;
};
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
  void *address() const noexcept { return nullptr; }
};
template <class P> struct coroutine_handle : coroutine_handle<> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
} // namespace std

struct Awaiter {
  int val;
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return val; }
};

struct Tag {};

struct B {
  int v;
  bool operator==(B) const { return true; }
  bool operator+(B) const { return false; }
  bool operator-() const { return false; }
  B &operator+=(B y) {
    v += y.v;
    return *this;
  }
  bool operator->*(Tag) const { return false; }
  Awaiter operator co_await() const { return {1}; }
};

namespace n1 {
struct D1 : B {};
int operator==(const B &, const D1 &) { return 42; }
int operator+(const B &, const D1 &) { return 17; }
int operator-(const D1 &) { return 23; }
int operator+=(B &a, const D1 &y) {
  a.v += y.v * 10;
  return a.v;
}
int operator->*(const D1 &, Tag) { return 31; }
Awaiter operator co_await(const D1 &) { return {55}; }
} // namespace n1

struct Task {
  struct promise_type {
    int out = 0;
    Task get_return_object() { return {&out}; }
    Awaiter initial_suspend() noexcept { return {0}; }
    Awaiter final_suspend() noexcept { return {0}; }
    void return_value(int x) { out = x; }
    void unhandled_exception() {}
  };
  int *p;
};

Task run_coro(n1::D1 d) { co_return co_await d; }

template <class T, class U> auto dep_eq(T x, U y) { return x == y; }
template <class T, class U> auto dep_add(T x, U y) { return x + y; }
template <class T> auto dep_neg(T x) { return -x; }
template <class T, class U> auto dep_addassign(T &x, U y) { return x += y; }
template <class T> auto dep_pm(T x, Tag t) { return x ->* t; }
template <class T> Task dep_coro(T x) { co_return co_await x; }

int main() {
  B b{2};
  n1::D1 d{3};

  auto r1 = b == d;
  static_assert(std::is_same_v<decltype(r1), int>);
  if (r1 != 42) return 1;

  auto r2 = dep_eq(b, d);
  static_assert(std::is_same_v<decltype(r2), int>);
  if (r2 != 42) return 2;

  auto r3 = b + d;
  static_assert(std::is_same_v<decltype(r3), int>);
  if (r3 != 17) return 3;
  if (dep_add(b, d) != 17) return 4;

  auto r4 = -d;
  static_assert(std::is_same_v<decltype(r4), int>);
  if (r4 != 23) return 5;
  if (dep_neg(d) != 23) return 6;

  B acc1{2};
  auto r5 = (acc1 += d);
  static_assert(std::is_same_v<decltype(r5), int>);
  if (r5 != 32 || acc1.v != 32) return 7;

  B acc2{2};
  if (dep_addassign(acc2, d) != 32 || acc2.v != 32) return 8;

  Tag t{};
  auto r6 = d ->* t;
  static_assert(std::is_same_v<decltype(r6), int>);
  if (r6 != 31) return 9;
  if (dep_pm(d, t) != 31) return 10;

  auto c1 = run_coro(d);
  if (*c1.p != 55) return 11;
  auto c2 = dep_coro(d);
  if (*c2.p != 55) return 12;

  return 0;
}
