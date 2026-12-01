// Exported module for BMI round-trip of coroutine implicit-suspend two-phase
// `operator co_await` lookup (WP-3888).
export module coro_suspend_tp;
export namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
}
export struct Never { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
export namespace pre_ns { struct PreTok {}; }
export Never operator co_await(pre_ns::PreTok) noexcept;
export template <class T> struct TaskInit {
  struct promise_type { TaskInit get_return_object(); T initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
export namespace lib {
template <class T> TaskInit<T> f1(T) { co_return; }
}
