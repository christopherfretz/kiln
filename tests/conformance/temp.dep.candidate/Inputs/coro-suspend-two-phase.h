// Shared header for PCH round-trip of coroutine implicit-suspend two-phase
// `operator co_await` lookup (WP-3888).
#pragma once
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
}
struct Never { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
namespace pre_ns { struct PreTok {}; }
Never operator co_await(pre_ns::PreTok) noexcept;
template <class T> struct TaskInit {
  struct promise_type { TaskInit get_return_object(); T initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
namespace lib {
template <class T> TaskInit<T> f1(T) { co_return; }
}
