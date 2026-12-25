// A program that uses <latch> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: stop
//@ stdout: 0
#include <cstdio>
#include <latch>
#include <semaphore>
#include <stop_token>
#include <thread>
int main() {
  std::latch l(1);
  std::counting_semaphore<3> s(1);
  s.acquire();
  std::jthread t([&] {
    l.count_down();
    s.release();
  });
  l.wait();
  s.acquire();
  std::stop_source q;
  std::stop_callback c(q.get_token(), [] { puts("stop"); });
  q.request_stop();
  printf("%d\n", (int)s.try_acquire());
}
