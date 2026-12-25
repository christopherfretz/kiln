// A program that uses <condition_variable> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <condition_variable>
#include <mutex>
#include <thread>
int main() {
  std::mutex m;
  std::condition_variable_any c;
  std::condition_variable d;
  bool r = false;
  std::jthread t([&](std::stop_token s) {
    std::unique_lock l(m);
    c.wait(l, s, [&] { return r; });
  });
  {
    std::lock_guard l(m);
    r = true;
  }
  c.notify_all();
  std::unique_lock l(m);
  printf("%d\n", (int)d.wait_for(l, std::chrono::milliseconds(1), [] { return true; }));
}
