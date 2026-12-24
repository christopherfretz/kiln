// `co_yield {y}`, `co_return {y}` and a call in a coroutine: the prvalue `y` is
// the parameter's object and is destroyed once ([class.temporary]/4, WP-6319).
//@ expect: run
//@ std: c++20
//@ stdout: co_yield: +2 y2 -2 +3 y3 -3 +9 r9 -9
//@ stdout: co_return: +2 r2 -2
//@ stdout: calls: +2 [2] -2 +3 [3] -3 +9 r9 -9
extern "C" int printf(const char *, ...);
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  void *p;
  void *address() const { return p; }
  static coroutine_handle from_address(void *a) { return {a}; }
  void destroy() { __builtin_coro_destroy(p); }
};
template <class P> struct coroutine_handle : coroutine_handle<void> {
  static coroutine_handle from_address(void *a) {
    coroutine_handle h;
    h.p = a;
    return h;
  }
  static coroutine_handle from_promise(P &r) { return from_address(__builtin_coro_promise(&r, alignof(P), true)); }
};
} // namespace std
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
struct Always {
  bool ready;
  bool await_ready() noexcept { return ready; }
  void await_suspend(std::coroutine_handle<>) noexcept {}
  void await_resume() noexcept {}
};
struct G {
  struct promise_type {
    G get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
    Always initial_suspend() { return {true}; }
    Always final_suspend() noexcept { return {false}; }
    Always yield_value(C c) {
      printf(" y%d", c.v);
      return {true};
    }
    void return_value(C c) { printf(" r%d", c.v); }
    void unhandled_exception() {}
  };
  std::coroutine_handle<promise_type> h;
};
void take(C c) { printf(" [%d]", c.v); }
G yields() {
  co_yield {(C{2})};
  co_yield {C(3)};
  co_return 9;
}
G returns() { co_return {(C{C{2}})}; }
G calls() {
  take({C(2)});
  co_await Always{true};
  take({(C{C{3}})});
  co_return 9;
}
int main() {
  printf("co_yield:");
  yields().h.destroy();
  printf("\n");
  printf("co_return:");
  returns().h.destroy();
  printf("\n");
  printf("calls:");
  calls().h.destroy();
  printf("\n");
}
