// A program that uses <chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2017-07-14 02:40:00 2017-07-14 02:40:37 2017-07-14 02:40:18 1
//@ stdout: 27s
//@ stdout: 1970-01-01 00:00:05
//@ stdout: 1
#include <cstdio>
#include <chrono>
#include <iostream>
#include <format>
int main() {
  using namespace std::chrono;
  sys_seconds s(1500000000s);
  auto u = clock_cast<utc_clock>(s);
  auto t = clock_cast<tai_clock>(s);
  auto g = clock_cast<gps_clock>(s);
  auto f = clock_cast<file_clock>(s);
  std::cout << u << " " << t << " " << g << " " << (clock_cast<system_clock>(f) == s) << "\n";
  std::cout << get_leap_second_info(u).elapsed << "\n";
  local_time<seconds> l(5s);
  std::cout << l << "\n";
  auto n = steady_clock::now();
  std::cout << (steady_clock::now() >= n) << "\n";
  static_assert(is_clock_v<utc_clock>);
}
