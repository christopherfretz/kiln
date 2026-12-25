// [time.format], [format.functions]: std::format of a time point with
// libc++ 19. Its `<__chrono/convert_to_tm.h>` calls, in a template,
// `std::__convert_to_tm<_Tm>(chrono::year_month_day{__ymd}, ...)` with
// `__ymd` a local of that class; at -fclang-compat=19 the call was rejected
// ("no matching function", WP-5987). Accepted by clang 19 and 22.
//@ args: -stdlib=libc++
//@ std: c++20
//@ expect: compile-ok
#include <chrono>
#include <cstdio>
#include <format>
#include <string>
int main() {
  puts(std::format("{:%F %T}", std::chrono::sys_seconds(std::chrono::seconds(86400))).c_str());
}
