// A program that uses <thread> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 3
#include <cstdio>
#include <thread>
#include <mutex>
#include <condition_variable>
#include <future>
#include <latch>
#include <barrier>
#include <semaphore>
#include <stop_token>
#include <shared_mutex>

int main() {
  std::atomic<int> n{0};
  {
    std::jthread a([&](std::stop_token) { n++; });
    std::jthread b([&] { n++; });
  }
  std::latch l(1);
  l.count_down();
  l.wait();
  std::counting_semaphore<4> s(1);
  s.acquire();
  auto f = std::async([] { return 3; });
  printf("%d %d\n", n.load(), f.get());
}
