// Token-less selections for coroutines (spec/ast.md §18.15, WP-3706):
// await_transform, operator co_await (member, ADL, udir, none/builtin),
// await_ready/suspend/resume, co_yield yield_value, co_return
// return_value/return_void, promise get_return_object, initial_suspend,
// final_suspend, unhandled_exception, get_return_object_on_allocation_failure,
// frame operator new/delete, and coroutine template per-specialization rows.
// The implicit initial and final suspend points are built at the first
// `co_await`, here inside `first`'s initializer: their rows are held by the
// coroutine, not claimed by `first` (§18.15.1, WP-3957).
//@ std: c++20
//@ written-refs: token-less-coroutines.refs
using size_t = decltype(sizeof 0);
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
struct MemAw {
  Ready operator co_await() const { return {}; }
};
namespace aw_ns {
struct AdlAw {};
Ready operator co_await(AdlAw) { return {}; }
} // namespace aw_ns
namespace udir_aw {
struct UAw {};
Ready operator co_await(UAw) { return {}; }
} // namespace udir_aw

struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    static Task get_return_object_on_allocation_failure() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    Ready yield_value(int) { return {}; }
    void return_value(int) {}
    void unhandled_exception() {}
    static void *operator new(size_t) noexcept;
    static void operator delete(void *) noexcept;
  };
};

struct TransTask {
  struct promise_type {
    TransTask get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    MemAw await_transform(int) { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

Task direct_coro() {
  auto first = co_await Ready{};
  (void)first;
  co_await Ready{};
  co_await MemAw{};
  co_await aw_ns::AdlAw{};
  {
    using namespace udir_aw;
    co_await udir_aw::UAw{};
  }
  co_yield 42;
  co_return 7;
}

TransTask transform_coro() {
  co_await 1;
  co_return;
}

template <class A> TransTask dep_coro(A a) {
  co_await a;
}

struct VoidTask {
  struct promise_type {
    VoidTask get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

template <class A> VoidTask dep_await(A a) {
  co_await a;
}

void use_dep() {
  dep_await(MemAw{});
  dep_await(aw_ns::AdlAw{});
  dep_await(Ready{});
}

// Templated coroutines whose first `co_await`/`co_yield` is in a variable's
// initializer: the specialization's implicit suspend rows are held by the
// coroutine pattern (in=ct, cy, CM::m, the lambda's operator()), not by `v`.
template <class T> Task ct() { T v = co_await Ready{}; co_return v; }
template Task ct<int>();
template <class T> Task cy() { T v = co_yield 1; co_return v; }
template Task cy<long>();
template <class T> struct CM { Task m() { T v = co_await Ready{}; co_return v; } };
template struct CM<int>;
template <class T> auto glam = []() -> Task { T v = co_await Ready{}; co_return v; };
Task use_glam() { return glam<int>(); }
