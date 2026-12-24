// A program that uses <chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2023-11-14 22:13:20 UTC Etc/UTC
//@ stdout: 2023-11-14 22:13:20 UTC +0000
//@ stdout: 0sUTC
//@ stdout: 9s 1
#include <cstdio>
#include <chrono>
#include <iostream>
#include <format>
#include <string>
int main() {
  using namespace std::chrono;
  auto z = locate_zone("UTC");
  zoned_time q(z, sys_seconds(1700000000s));
  std::cout << q << " " << z->name() << "\n";
  std::cout << std::format("{:%F %T %Z %z}", q) << "\n";
  auto i = z->get_info(sys_seconds(0s));
  std::cout << i.offset << i.abbrev << "\n";
  std::cout << z->to_sys(local_seconds(9s)).time_since_epoch() << " "
            << (get_tzdb().zones.size() > 10) << "\n";
}
