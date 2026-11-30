// [temp.dep.candidate]/1, [expr.await]/3.3, [expr.yield]/1: a dependent
// `co_await` or `co_yield` records the definition-context unqualified lookup
// set for `operator co_await` even when the operand has a non-overloadable
// type (`int`, `T*`, braced-init-list), because `await_transform` /
// `yield_value` can produce a class awaitable at instantiation (WP-3805).
// A non-ADL `operator co_await` declared after the template must not be found
// by point-of-instantiation lookup.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 70:12 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 87:19 note "in instantiation of function template specialization 'f_int<int>' requested here"
//@ diag: 85:3 note "'operator co_await' should be declared prior to the call site or in namespace 'n'"
//@ diag: 74:12 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 88:19 note "in instantiation of function template specialization 'f_ptr<int>' requested here"
//@ diag: 85:3 note "'operator co_await' should be declared prior to the call site or in namespace 'n'"
//@ diag: 78:12 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 89:21 note "in instantiation of function template specialization 'f_yield<int>' requested here"
//@ diag: 85:3 note "'operator co_await' should be declared prior to the call site or in namespace 'n'"
//@ diag: 82:12 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 90:28 note "in instantiation of function template specialization 'f_yield_braced<int>' requested here"
//@ diag: 85:3 note "'operator co_await' should be declared prior to the call site or in namespace 'n'"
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

namespace n {
struct X {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  int await_resume() { return 1; }
};
} // namespace n

struct Y {
  bool await_ready() { return true; }
  void await_suspend(std::coroutine_handle<>) {}
  double await_resume() { return 2; }
};

template <class T> struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
    n::X await_transform(int) { return {}; }
    n::X await_transform(int *) { return {}; }
    n::X yield_value(int) { return {}; }
  };
};

template <class T> task<T> f_int() {
  auto r = co_await 1;
}

template <class T> task<T> f_ptr(T *p) {
  auto r = co_await p;
}

template <class T> task<T> f_yield() {
  auto r = co_yield 1;
}

template <class T> task<T> f_yield_braced() {
  auto r = co_yield {1};
}

Y operator co_await(n::X);

task<int> g_int = f_int<int>();
task<int> g_ptr = f_ptr<int>(nullptr);
task<int> g_yield = f_yield<int>();
task<int> g_yield_braced = f_yield_braced<int>();
