// A program that uses <charconv> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: 1.1000000000000000888178419700125232
//@ stdout: 1.199999999999ap+0
//@ stdout: 1.1000000000000000888178419700125232e+00
//@ stdout: 1.100
//@ stdout: -0
//@ stdout: -0p+0
//@ stdout: -0e+00
//@ stdout: -0.000
//@ stdout: 1024
//@ stdout: 1p+10
//@ stdout: 1.024e+03
//@ stdout: 1024.000
//@ stdout: 0.0001000000000000000047921736023859296
//@ stdout: 1.a36e2eb1c432dp-14
//@ stdout: 1.000000000000000047921736023859296e-04
//@ stdout: 0.000
//@ stdout: err
//@ stdout: 0 3 1.5
//@ stdout: 0 6 -25
//@ stdout: 0 1 1
//@ stdout: 0 3 nan
//@ stdout: 22 0 0
#include <cstdio>
#include <charconv>
#include <stdfloat>
#include <initializer_list>
using F = std::float128_t;
int main() {
  char b[256];
  auto s = [&](std::to_chars_result r) {
    if (r.ec != std::errc{})
      puts("err");
    else {
      *r.ptr = 0;
      puts(b);
    }
  };
  volatile double h = 1.1;
  for (F x : {(F)h, (F)-0.0, (F)1024, (F)0.0001}) {
    s(std::to_chars(b, b + 255, x));
    s(std::to_chars(b, b + 255, x, std::chars_format::hex));
    s(std::to_chars(b, b + 255, x, std::chars_format::scientific));
    s(std::to_chars(b, b + 255, x, std::chars_format::fixed, 3));
  }
  s(std::to_chars(b, b + 1, (F)h));
  for (const char *q : {"1.5", "-2.5e1", "1p3", "nan", "x"}) {
    F f = 0;
    const char *e = q;
    while (*e)
      ++e;
    auto r = std::from_chars(q, e, f);
    printf("%d %ld %g\n", (int)r.ec, (long)(r.ptr - q), (double)f);
  }
}
