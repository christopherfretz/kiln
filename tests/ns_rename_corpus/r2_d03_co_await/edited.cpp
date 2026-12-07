// RENAME llvm -> mason
namespace std {
template<class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template<class P = void> struct coroutine_handle;
template<> struct coroutine_handle<void> { static coroutine_handle from_address(void*) noexcept { return {}; } void* address() const noexcept { return nullptr; } };
template<class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void*) noexcept { return {}; } static coroutine_handle from_promise(P&) noexcept { return {}; } };
}
struct SN { bool await_ready() noexcept { return true; } void await_suspend(std::coroutine_handle<>) noexcept {} void await_resume() noexcept {} };
struct Task { struct promise_type { Task get_return_object() { return {}; } SN initial_suspend() { return {}; } SN final_suspend() noexcept { return {}; } void return_void() {} void unhandled_exception() {} }; };
namespace mason { struct A {}; struct Aw1 { bool await_ready() { return true; } void await_suspend(std::coroutine_handle<>) {} int await_resume() { return 0; } }; Aw1 operator co_await(const A&) { return {}; } }
struct Aw2 { bool await_ready() { return true; } void await_suspend(std::coroutine_handle<>) {} char await_resume() { return 0; } };
namespace mason { Aw2 operator co_await(mason::A&) { return {}; } }
Task co() { mason::A a; auto v = co_await a; static_assert(sizeof(v) == sizeof(int)); }
