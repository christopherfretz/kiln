// [stmt.for]/1, [expr.await]: a `co_await` whose operand holds an
// immediate invocation, in the increment of a `for`: it suspends after the
// body, also after a `continue` (WP-6206).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: b0 s r b1 s r d 2
#include <coroutine>
extern "C" int printf(const char *, ...);

consteval int one() { return 1; }

struct Task {
  struct promise_type {
    int sum = 0;
    Task get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_always final_suspend() noexcept { return {}; }
    void return_value(int v) { sum = v; }
    void unhandled_exception() {}
  };
  std::coroutine_handle<promise_type> handle;
};
struct Step {
  int value;
  bool await_ready() { return false; }
  void await_suspend(std::coroutine_handle<>) { printf("s "); }
  int await_resume() { printf("r "); return value; }
};
Task coroutine(int n) {
  int r = 0;
  for (int i = 0; i < n; i += co_await Step{one()}) {
    printf("b%d ", i);
    ++r;
    if (i == 0) continue;
  }
  printf("d ");
  co_return r;
}

int main() {
  Task t = coroutine(2);
  while (!t.handle.done()) t.handle.resume();
  printf("%d\n", t.handle.promise().sum);
  t.handle.destroy();
}
