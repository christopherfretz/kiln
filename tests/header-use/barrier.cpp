// A program that uses <barrier> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <barrier>
#include <thread>
int main() {
  int c = 0;
  std::barrier b(2, [&]() noexcept { c++; });
  {
    std::jthread t([&] { b.arrive_and_wait(); });
    b.arrive_and_wait();
  }
  printf("%d\n", c);
}
