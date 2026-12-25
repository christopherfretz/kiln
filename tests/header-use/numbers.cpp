// A program that uses <numbers> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 3.141593 2.718
#include <cstdio>
#include <numbers>
int main() { printf("%.6f %.3Lf\n", std::numbers::pi, std::numbers::e_v<long double>); }
