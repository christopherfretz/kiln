// Expansion statements inside non-template coroutines (WP-4313):
// a non-template coroutine's implicit initial/final suspend rows
// (`operator-co-await`, `await-ready`, `await-suspend`, `await-resume` at the
// function's location) stay in the main table whether the first `co_await`
// appears inside a `template for` body (`coro_first_in_expansion`) or before
// it (`coro_before_expansion`), while the `co_await` inside the expansion
// records its token-less rows in the per-specialization table keyed to the
// coroutine. A template coroutine (`dep_coro_expansion`) keeps both in its
// specialization's table.
//@ std: c++26
//@ written-refs: expansion-stmt-coroutine.refs
//@ requires: clang>=23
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

struct OtherReady {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 2; }
};

struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_value(int) {}
    void unhandled_exception() {}
  };
};

Task coro_first_in_expansion() {
  int n = 0;
  template for (auto aw : {Ready{}, OtherReady{}}) {
    n += co_await aw;
  }
  co_return n;
}

Task coro_before_expansion() {
  int n = co_await Ready{};
  template for (auto aw : {Ready{}, OtherReady{}}) {
    n += co_await aw;
  }
  co_return n;
}

template <class A>
Task dep_coro_expansion(A a) {
  int n = 0;
  template for (auto aw : {a, OtherReady{}}) {
    n += co_await aw;
  }
  co_return n;
}

Task use_dep = dep_coro_expansion(Ready{});

// Lambda coroutine inside an expansion body keeps ALL of its prologue rows
// (promise, operator new/delete, initial/final suspends) keyed together under
// `spec=lam` (or `spec=tlam<int>`), not split across main and spec tables.
void lam() {
  template for (auto aw : {Ready{}, OtherReady{}}) {
    auto c = [aw]() -> Task {
      int r = co_await aw;
      co_return r;
    };
    (void)c();
  }
}

template <class T>
void tlam(T) {
  template for (auto aw : {Ready{}, OtherReady{}}) {
    auto c = [aw]() -> Task {
      int r = co_await aw;
      co_return r;
    };
    (void)c();
  }
}

void use_lams() {
  lam();
  tlam(0);
}
