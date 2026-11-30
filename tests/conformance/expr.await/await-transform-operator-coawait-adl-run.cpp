// [expr.await]/3.2-3.3, [over.match.oper]/1 (WP-3790): non-member
// `operator co_await` lookup runs on the result of `promise.await_transform`
// (and `promise.yield_value` for `co_yield`, [expr.yield]/1), not on the
// pre-transform operand. Adding `d::operator co_await(d::Aw)` does not affect
// `co_await d::Aw{}` when `await_transform(d::Aw)` returns `x::X` or `y::Y`,
// whereas `y::operator co_await(y::Y)` is found by ADL on the transformed
// result.
//@ expect: run
//@ std: c++20
#include <coroutine>

namespace d {
struct Aw {};
struct Aw2 {};
struct WrongAwaiter {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 999; }
};
WrongAwaiter operator co_await(Aw) { return {}; }
WrongAwaiter operator co_await(Aw2) { return {}; }
} // namespace d

namespace x {
struct X {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 11; }
};
} // namespace x

namespace y {
struct Y {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 22; }
};
struct YAwaiter {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 42; }
};
YAwaiter operator co_await(Y) { return {}; }
} // namespace y

struct atask {
  struct promise_type {
    int result = -1;
    atask get_return_object() {
      return atask{std::coroutine_handle<promise_type>::from_promise(*this)};
    }
    std::suspend_never initial_suspend() noexcept { return {}; }
    std::suspend_always final_suspend() noexcept { return {}; }
    x::X await_transform(d::Aw) { return {}; }
    y::Y await_transform(d::Aw2) { return {}; }
    y::Y yield_value(d::Aw2) { return {}; }
    void return_value(int v) { result = v; }
    void unhandled_exception() {}
  };
  std::coroutine_handle<promise_type> h;
  atask(std::coroutine_handle<promise_type> c) : h(c) {}
  atask(atask&& o) : h(o.h) { o.h = {}; }
  ~atask() {
    if (h) h.destroy();
  }
  int result() const { return h.promise().result; }
};

template <class T> atask cot(T t) {
  int v = co_await t;
  co_return v;
}

atask direct() {
  int a = co_await d::Aw{};
  int b = co_await d::Aw2{};
  int c = co_yield d::Aw2{};
  co_return a * 10000 + b * 100 + c;
}

int main() {
  atask t1 = cot(d::Aw{});
  atask t2 = cot(d::Aw2{});
  atask t3 = direct();
  if (t1.result() != 11) return 1;
  if (t2.result() != 42) return 2;
  if (t3.result() != 114242) return 3;
  return 0;
}
