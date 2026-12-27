// A program that uses <coroutine> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 14
#include <cstdio>
#include <coroutine>
struct G {
  struct promise_type {
    int v;
    G get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
    std::suspend_always initial_suspend() { return {}; }
    std::suspend_always final_suspend() noexcept { return {}; }
    std::suspend_always yield_value(int i) {
      v = i;
      return {};
    }
    void return_void() {}
    void unhandled_exception() { throw; }
  };
  std::coroutine_handle<promise_type> h;
  ~G() { h.destroy(); }
};
G g(int n) {
  for (int i = 0; i < n; ++i)
    co_yield i *i;
}
int main() {
  auto x = g(4);
  int s = 0;
  while (x.h.resume(), !x.h.done())
    s += x.h.promise().v;
  printf("%d\n", s);
}
