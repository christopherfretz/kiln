// [temp.dep.candidate]/1, [expr.await]/3.3, [expr.yield]/1: accepted controls
// for dependent `co_await`/`co_yield` with non-overloadable operands
// (`int`, `T*`, braced-init-list) (WP-3805):
// - an `operator co_await` declared before the template is found;
// - an `operator co_await` in an associated namespace of the transformed
//   awaitable is found by ADL even when declared after the template;
// - with no visible or ADL `operator co_await` (or only a non-viable late one),
//   the transformed awaitable is used directly as the awaiter.
//@ expect: compile-ok
//@ std: c++20
namespace std {
template <class R, class... Args> struct coroutine_traits {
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
struct suspend_never {
  bool await_ready() const noexcept { return true; }
  void await_suspend(coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
} // namespace std

template <class A, class B> inline constexpr bool is_same_v = false;
template <class A> inline constexpr bool is_same_v<A, A> = true;

namespace n_before {
struct X {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  int await_resume() { return 1; }
};
} // namespace n_before

namespace n_adl {
struct X {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  int await_resume() { return 1; }
};
} // namespace n_adl

namespace n_none {
struct X {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  int await_resume() { return 1; }
};
} // namespace n_none

struct Other {};

struct Y {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  double await_resume() { return 2; }
};

Y operator co_await(n_before::X);

template <class X> struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
    X await_transform(int) { return {}; }
    X await_transform(int *) { return {}; }
    X yield_value(int) { return {}; }
  };
};

template <class X, class Expected, class T> task<X> check(T *p) {
  auto r1 = co_await 1;
  static_assert(is_same_v<decltype(r1), Expected>);
  auto r2 = co_await p;
  static_assert(is_same_v<decltype(r2), Expected>);
  auto r3 = co_yield 1;
  static_assert(is_same_v<decltype(r3), Expected>);
  auto r4 = co_yield {1};
  static_assert(is_same_v<decltype(r4), Expected>);
}

namespace n_adl {
Y operator co_await(X);
} // namespace n_adl

// Non-viable late operator must not interfere with `n_none::X`.
Y operator co_await(Other);

void test(int *p) {
  check<n_before::X, double>(p);
  check<n_adl::X, double>(p);
  check<n_none::X, int>(p);
}
