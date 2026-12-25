// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC -Wl,--whole-archive,-lstdc++exp,--no-whole-archive
//@ stdout: ok
#include <cstdio>
#include <chrono>
#include <format>
#include <string_view>
#include <stacktrace>
template class std::chrono::duration<long, std::milli>;
template class std::chrono::time_point<std::chrono::system_clock>;
template class std::chrono::hh_mm_ss<std::chrono::milliseconds>;
template class std::chrono::zoned_time<std::chrono::seconds>;
template class std::formatter<int>;
template class std::formatter<double>;
template class std::formatter<std::string_view>;
template class std::formatter<std::chrono::sys_seconds>;
template class std::basic_format_arg<std::format_context>;
template class std::basic_stacktrace<std::allocator<std::stacktrace_entry>>;
int main() { puts("ok"); }
