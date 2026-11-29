// [temp.dep.candidate]/1, [expr.await]/3.3: ordinary unqualified lookup for
// non-member `operator co_await` in a dependent `co_await` runs at the
// template definition point (not at instantiation). A non-ADL `operator
// co_await` declared before the template is found; one declared after the
// template is not found (WP-3706). (GCC 16 accepts and omits two-phase lookup
// for `operator co_await`.)
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 48:3 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 54:14 note "in instantiation of function template specialization 'run<n::Late>' requested here"
//@ diag: 51:4 note "'operator co_await' should be declared prior to the call site or in namespace 'n'"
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
}
struct Aw {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Aw initial_suspend() noexcept { return {}; }
    Aw final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
namespace n {
struct Ok {};
struct Late {};
}

Aw operator co_await(n::Ok) { return {}; }

template <class T> Task run(T x) {
  co_await x;
}

Aw operator co_await(n::Late) { return {}; }

void ok() { run(n::Ok{}); }
void bad() { run(n::Late{}); }
