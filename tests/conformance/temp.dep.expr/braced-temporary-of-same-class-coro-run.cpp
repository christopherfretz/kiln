// [stmt.return.coroutine], [expr.yield]: the operand `Y{y}` of a co_return
// or co_yield in a template is a prvalue of the class `Y`, not the bare list
// `{y}`, so `return_value(const Y&)` and `yield_value(const Y&)` are chosen
// beside an overload taking an initializer_list (WP-5987, wrong at
// -fclang-compat=19). Matches clang 19 and 22.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ stdout: 1 1 2 2
#include <coroutine>
#include <initializer_list>
extern "C" int printf(const char*, ...);

struct Y { Y() = default; Y(int) {} };
struct Base {
  int v = 0;
  std::suspend_never initial_suspend() { return {}; }
  std::suspend_always final_suspend() noexcept { return {}; }
  void unhandled_exception() {}
};
template <class P> struct Handle {
  std::coroutine_handle<P> h;
  ~Handle() { h.destroy(); }
  int v() { return h.promise().v; }
};
template <class T> struct Ret {
  struct promise_type : Base {
    std::coroutine_handle<promise_type> get_return_object() {
      return std::coroutine_handle<promise_type>::from_promise(*this);
    }
    void return_value(const Y&) { v = 1; }
    void return_value(std::initializer_list<Y>) { v = 2; }
  };
  Handle<promise_type> h;
  Ret(std::coroutine_handle<promise_type> c) : h{c} {}
};
template <class T> struct Yield {
  struct promise_type : Base {
    std::coroutine_handle<promise_type> get_return_object() {
      return std::coroutine_handle<promise_type>::from_promise(*this);
    }
    void return_void() {}
    std::suspend_never yield_value(const Y&) { v = 1; return {}; }
    std::suspend_never yield_value(std::initializer_list<Y>) { v = 2; return {}; }
  };
  Handle<promise_type> h;
  Yield(std::coroutine_handle<promise_type> c) : h{c} {}
};
template <class T> Ret<T> r1(T) { Y y{}; co_return Y{y}; }
template <class T> Yield<T> y1(T) { Y y{}; co_yield Y{y}; }
template <class T> Ret<T> r2(T) { Y y{}; co_return {y}; }
template <class T> Yield<T> y2(T) { Y y{}; co_yield {y}; }
int main() {
  auto a = r1(0);
  auto b = y1(0);
  auto c = r2(0);
  auto d = y2(0);
  printf("%d %d %d %d\n", a.h.v(), b.h.v(), c.h.v(), d.h.v());
}
