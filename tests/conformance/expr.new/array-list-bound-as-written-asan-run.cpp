// [expr.new]/20, [dcl.init.aggr]/7: `new T[n]{a, b}` with as many elements as
// written, a temporary alive in the full-expression and an element that can
// leave: `delete[]` destroys the elements, nothing before it does. A second
// destruction of the std::string member frees its storage twice, a report
// under AddressSanitizer (WP-5995).
//@ expect: run
//@ std: c++20
//@ requires: sanitizer-runtime
//@ args: -fsanitize=address
//@ env: ASAN_OPTIONS=detect_leaks=0
//@ skip(clang): destroys the elements twice
//@ stdout: jump: 2 of a string that is not stored in the object|left|
//@ stdout: rows: 2 of a string that is not stored in the object|left|
//@ stdout: ready: 2 of a string that is not stored in the object|
//@ stdout: resumed: 2 of a string that is not stored in the object|
#include <coroutine>
#include <cstdio>
#include <string>
struct T { std::string s; };
struct Tmp { ~Tmp() {} };
T mk(const Tmp& = Tmp()) { return T{"1 of a string that is not stored in the object"}; }
T mk2() { return T{"2 of a string that is not stored in the object"}; }
int two = 2;
void jump(bool k) {
  T* p = new T[two]{mk(), ({ if (k) { std::printf("left"); return; } mk2(); })};
  std::printf("%s", p[1].s.c_str());
  delete[] p;
}
void rows(bool k) {
  T(*p)[2] = new T[two][2]{{mk(), mk()}, {mk(), ({ if (k) { std::printf("left"); return; } mk2(); })}};
  std::printf("%s", p[1][1].s.c_str());
  delete[] p;
}
struct Aw {
  bool ready;
  bool await_ready() { return ready; }
  void await_suspend(std::coroutine_handle<>) {}
  T await_resume() { return mk2(); }
};
struct Co {
  struct promise_type {
    Co get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_always final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
  std::coroutine_handle<promise_type> h;
};
Co coro(bool ready) {
  T* p = new T[two]{mk(), co_await Aw{ready}};
  std::printf("%s", p[1].s.c_str());
  delete[] p;
}
int main() {
  std::printf("jump: ");
  jump(false);
  std::printf("|");
  jump(true);
  std::printf("|\nrows: ");
  rows(false);
  std::printf("|");
  rows(true);
  std::printf("|\nready: ");
  coro(true).h.destroy();
  std::printf("|\nresumed: ");
  Co c = coro(false);
  c.h.resume();
  c.h.destroy();
  std::printf("|\n");
}
