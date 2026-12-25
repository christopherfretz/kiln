// A program that uses <chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3
//@ stdout: 1500000027
#include <cstdio>
#include <chrono>
#include <sstream>
#include <iostream>

int main() {
  std::cout << std::chrono::floor<std::chrono::days>(
                   std::chrono::system_clock::from_time_t(86400 * 3))
                   .time_since_epoch()
                   .count()
            << "\n";
  auto z =
      std::chrono::utc_clock::from_sys(std::chrono::sys_seconds(std::chrono::seconds(1500000000)));
  std::cout << z.time_since_epoch().count() << "\n";
}
