namespace std { template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; }; template <> struct coroutine_handle<void> { template <class P> coroutine_handle(coroutine_handle<P>) noexcept; coroutine_handle() noexcept; };
struct always { bool await_ready() noexcept; void await_suspend(coroutine_handle<>) noexcept; void await_resume() noexcept; }; }
struct Co { struct promise_type { Co get_return_object(); std::always initial_suspend(); std::always final_suspend() noexcept; void return_void(); void unhandled_exception(); template <class T> std::always yield_value(T &); }; };
