// A program that uses <chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2024-02-29 2025-02-29 is not a valid date 2024/Mar/Mon[2] 2024/Mar/Fri[last] Dec/25
//@ stdout: Thu Sun[3] 5 59 00
//@ stdout: 2024-02-29 13:05:07.089|01 PM|060 Thu Thursday Feb February|24 20|4 4|09 08|02/29/24 13:05 13:05:07.089|29
//@ stdout: 5ms 3us       7s 01:01
//@ stdout: 2024-02-29 13h 3s 01:01:01.001
//@ stdout: 31
#include <cstdio>
#include <chrono>
#include <format>
#include <sstream>
#include <iostream>
int main() {
  using namespace std::chrono;
  year_month_day d = 2024y / February / last;
  std::cout << d << " " << (d + months(12)) << " " << (2024y / 3 / Monday[2]) << " "
            << (2024y / 3 / Friday[last]) << " " << (December / 25) << "\n";
  sys_days s = d;
  std::cout << weekday(s) << " " << weekday_indexed(Sunday, 3) << " "
            << year_month_weekday(s).index() << " " << (s - sys_days(2024y / 1 / 1)).count() << " "
            << (2023y).is_leap() << (2023y / 2 / 29).ok() << "\n";
  auto t = sys_days(d) + 13h + 5min + 7s + 89ms;
  std::cout << std::format(
                   "{:%Y-%m-%d %H:%M:%S|%I %p|%j %a %A %b %B|%y %C|%u %w|%V %U|%D %R %T|%e}", t)
            << "\n";
  std::cout << std::format("{:%Q%q} {} {:>8} {:%H:%M}", 5ms, 3us, 7s, 3700s) << "\n";
  std::cout << floor<days>(t) << " " << round<hours>(t - floor<days>(t)) << " " << abs(-3s) << " "
            << hh_mm_ss(3661001ms) << "\n";
  std::cout << make12(15h).count() << is_pm(15h) << "\n";
}
