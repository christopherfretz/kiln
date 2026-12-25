// A program that uses <mutex> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 1
#include <cstdio>
#include <mutex>
#include <shared_mutex>
#include <chrono>
int main() {
  std::mutex a, b;
  std::recursive_timed_mutex c;
  {
    std::scoped_lock l(a, b, c);
  }
  std::once_flag f;
  int n = 0;
  std::call_once(f, [&] { n++; });
  std::call_once(f, [&] { n++; });
  std::shared_mutex s;
  std::shared_lock q(s);
  std::unique_lock u(a, std::try_to_lock);
  std::shared_timed_mutex t;
  std::shared_lock r(t, std::chrono::milliseconds(1));
  printf("%d %d %d\n", n, (int)u.owns_lock(), (int)r.owns_lock());
}
