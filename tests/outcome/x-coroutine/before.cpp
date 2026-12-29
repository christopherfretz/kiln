namespace std {
template<class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template<class P = void> struct coroutine_handle {
  static coroutine_handle from_address(void*) noexcept;
  void* address() const noexcept;
};
template<> struct coroutine_handle<void> {
  template<class P> coroutine_handle(coroutine_handle<P>) noexcept;
  static coroutine_handle from_address(void*) noexcept;
  void* address() const noexcept;
};
}
struct Always {
  bool await_ready() noexcept;
  void await_suspend(std::coroutine_handle<>) noexcept;
  int await_resume() noexcept;
};
struct Maybe {
  bool await_ready() noexcept;
  bool await_suspend(std::coroutine_handle<>) noexcept;
  int await_resume() noexcept;
};
struct Task {
  struct promise_type {
    Task get_return_object();
    Always initial_suspend() noexcept;
    Always final_suspend() noexcept;
    Always yield_value(int);
    Always yield_value(long);
    void return_value(int);
    void unhandled_exception();
  };
};
Task awaits() { co_return co_await Always{}; }
Task yields() { co_yield 1; co_return 0; }
Task same() { co_yield 1; co_return co_await Maybe{}; }
