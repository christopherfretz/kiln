// RENAME llvm -> mason
namespace std {
template<class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template<class P = void> struct coroutine_handle;
template<> struct coroutine_handle<void> { static coroutine_handle from_address(void*) noexcept { return {}; } void* address() const noexcept { return nullptr; } };
template<class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void*) noexcept { return {}; } static coroutine_handle from_promise(P&) noexcept { return {}; } };
}
struct SN { bool await_ready() noexcept { return true; } void await_suspend(std::coroutine_handle<>) noexcept {} void await_resume() noexcept {} };
namespace other { struct Aw0 { bool await_ready() noexcept { return true; } void await_suspend(std::coroutine_handle<>) noexcept {} void await_resume() noexcept {} }; }
struct Task { struct promise_type { Task get_return_object() { return {}; } SN initial_suspend() { return {}; } SN final_suspend() noexcept { return {}; } void return_void() {} void unhandled_exception() {} SN await_transform(int) { return {}; } }; };
namespace mason { other::Aw0 await_transform(int); struct promise_type {}; void return_void(); }
namespace mason { Task co() { co_await 1; } }
