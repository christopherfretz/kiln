// A program that uses <chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2020-02-29 Sat 01:01:01 2min 1970-01-02 00:00:00
#include <cstdio>
#include <chrono>
#include <sstream>
#include <format>
int main() {
  using namespace std::chrono;
  auto d = 2020y / February / 29d;
  sys_days s = d;
  auto w = weekday(s);
  hh_mm_ss h(3661s);
  std::ostringstream o;
  o << d << " " << w << " " << h << " " << round<minutes>(95s)
    << std::format(" {:%F %T}", sys_seconds(86400s));
  puts(o.str().c_str());
}
