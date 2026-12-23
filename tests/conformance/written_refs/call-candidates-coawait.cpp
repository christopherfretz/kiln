// The candidates of `operator co_await` (spec/ast.md §18.13.11, WP-5763):
// what the unqualified and argument-dependent lookups found, the function
// not selected among them, in a coroutine, in a coroutine template's
// specializations, and with no function selected ([expr.await]/3.2).
//@ std: c++20
//@ written-refs: call-candidates-coawait.refs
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
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};
struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
struct Any { Any(...) noexcept; };
Ready operator co_await(Any) noexcept;
namespace acme {
struct Aw {};
Ready operator co_await(Aw);
struct Low { Low(Aw) noexcept; }; Ready operator co_await(Low) noexcept;
} // namespace acme
namespace legacy { struct Aw {}; }
task one() { co_await acme::Aw{}; }
task two() { co_await legacy::Aw{}; }
template <class T> task each(T t) { co_await t; }
task three() { return each(acme::Aw{}); }
task four() { return each(legacy::Aw{}); }
