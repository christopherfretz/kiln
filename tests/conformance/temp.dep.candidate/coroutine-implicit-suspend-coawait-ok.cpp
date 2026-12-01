// [dcl.fct.def.coroutine]/5, [temp.dep.candidate]/1: positive controls for
// implicit `initial_suspend`/`final_suspend` `operator co_await` lookup in a
// coroutine template: an operator visible at the template definition (before
// the template, not ADL-reachable) and an ADL-reachable operator declared after
// the template are both found (WP-3888).
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
}
struct Never { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
namespace pre_ns { struct PreTok {}; }
namespace adl_ns { struct AdlTok {}; }
Never operator co_await(pre_ns::PreTok) noexcept;
template <class T> struct TaskInit {
  struct promise_type { TaskInit get_return_object(); T initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
template <class T> struct TaskFinal {
  struct promise_type { TaskFinal get_return_object(); Never initial_suspend() noexcept; T final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
namespace lib {
template <class T> TaskInit<T> f1(T) { co_return; }
template <class T> TaskFinal<T> f2(T) { co_return; }
}
namespace adl_ns { Never operator co_await(AdlTok) noexcept; }
void use() {
  lib::f1(pre_ns::PreTok{});
  lib::f2(pre_ns::PreTok{});
  lib::f1(adl_ns::AdlTok{});
  lib::f2(adl_ns::AdlTok{});
}
