// [expr.await]/5, [expr.yield]/1, [class.temporary]/4: the result object of
// `co_await` and `co_yield` is passed on by braces and by a by-value
// parameter, and is destroyed once, whether or not the coroutine suspends;
// objects that live across a suspension are too (WP-5995).
//@ expect: run
//@ std: c++20
//@ stdout: braces 1/1/0
//@ stdout: by value 1/1/0
//@ stdout: across 3/3/0
//@ stdout: yield 2/2/0
//@ stdout: parameter 4/4/0
//@ stdout: braces 1/1/0
//@ stdout: by value 1/1/0
//@ stdout: across 3/3/0
//@ stdout: yield 2/2/0
//@ stdout: parameter 4/4/0
//@ stdout: destroyed while suspended 2/2/0
#include <coroutine>
extern "C" int printf(const char*, ...);
int made, gone, wrong, n;
void* live[64];
void born(void* p) { ++made; live[n++] = p; }
void dead(void* p) {
  ++gone;
  for (int i = 0; i < n; ++i) if (live[i] == p) { live[i] = live[--n]; return; }
  ++wrong;
}
struct M {
  int v;
  M(int v = 0) : v(v) { born(this); }
  M(const M& o) : v(o.v) { born(this); }
  ~M() { dead(this); }
};
struct Y { M a; };
struct Task {
  struct promise_type;
  std::coroutine_handle<promise_type> h;
};
struct Await {
  bool ready;
  bool await_ready() { return ready; }
  void await_suspend(std::coroutine_handle<>) {}
  Y await_resume() { return Y{}; }
};
struct Task::promise_type {
  Task get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
  std::suspend_always initial_suspend() noexcept { return {}; }
  std::suspend_always final_suspend() noexcept { return {}; }
  Await yield_value(const Y&) { return {false}; }
  void return_void() {}
  void unhandled_exception() { throw; }
};
void f(const Y&) {}
void v(Y) {}
void g(const Y&, const Y&) {}
Task braces(bool r) { f(Y{co_await Await{r}}); }
Task value(bool r) { v({co_await Await{r}}); }
Task across(bool r) { Y y = Y{Y{}}; g(Y{Y{}}, Y{(co_await Await{r})}); }
Task yield(bool) { f(Y{co_yield Y{Y{}}}); }
Task parameter(bool r, Y y) { f(Y{Y{y}}); co_await Await{r}; }
void run(Task t) {
  while (!t.h.done()) t.h.resume();
  t.h.destroy();
}
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
int main() {
  for (int i = 0; i < 2; ++i) {
    bool r = i;
    T("braces", run(braces(r)))
    T("by value", run(value(r)))
    T("across", run(across(r)))
    T("yield", run(yield(r)))
    T("parameter", run(parameter(r, Y{Y{}})))
  }
  T("destroyed while suspended", Task t = across(false); t.h.resume(); t.h.destroy())
}
