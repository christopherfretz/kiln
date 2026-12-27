// A program that uses <coroutine> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: co
#include <cstdio>
#include <coroutine>

int main() {
  struct T {
    struct promise_type {
      T get_return_object() { return {}; }
      std::suspend_never initial_suspend() { return {}; }
      std::suspend_never final_suspend() noexcept { return {}; }
      void return_void() {}
      void unhandled_exception() {}
    };
  };
  auto f = []() -> T {
    puts("co");
    co_return;
  };
  f();
}
