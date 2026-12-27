// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 1.1 ap-2 3.25 1.000000e+300
#include <cstdio>
#include <format>
#include <string>

int main() { puts(std::format("{} {:a} {:.10g} {:e}", 1.1L, 2.5L, 3.25L, 1e300).c_str()); }
