// WP-3805 (spec/ast.md §18.12.2, §18.13.6; spec/sema.md): dependent `co_await`
// and `co_yield` with non-overloadable operands (`int`, `T*`) record their
// definition-context `operator co_await` lookup set and template-definition
// `using namespace` directives (`SpecRef::udir`), and ignore `using namespace`
// directives added after the template so specialization rows agree with the
// definition set.
//@ std: c++20
//@ written-refs: operators-coawait-udir.refs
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
  void await_resume() const noexcept {}
};

namespace m {
struct Aw {};
} // namespace m

namespace u_before {
struct UAw {};
Ready operator co_await(m::Aw) { return {}; }
Ready operator co_await(UAw) { return {}; }
} // namespace u_before

namespace u_after {
struct AdlAw {};
Ready operator co_await(AdlAw) { return {}; }
} // namespace u_after

template <class A> struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
    A await_transform(int) { return {}; }
    A await_transform(int *) { return {}; }
    A yield_value(int) { return {}; }
  };
};

using namespace u_before;

template <class A, class T> Task<A> dep_coro(T *p) {
  co_await 1;
  co_await p;
  co_yield 1;
}

using namespace u_after;

void use(int *p) {
  dep_coro<m::Aw>(p);
  dep_coro<u_before::UAw>(p);
  dep_coro<u_after::AdlAw>(p);
}
