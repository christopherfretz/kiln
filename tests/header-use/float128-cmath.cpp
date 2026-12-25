// A program that uses <cmath> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout-file: Inputs/float128-cmath.stdout
#include <cstdio>
#include <cmath>
#include <stdfloat>
#include <type_traits>
using F = std::float128_t;
#define C(e) printf("%s %.3g\n", #e, (double)(e))
int main() {
  volatile double h = .5;
  F a = (F)h, b = (F)(h + 1);
  static_assert(std::is_same_v<decltype(std::sin(a)), F>);
  C(std::acos(a));
  C(std::asin(a));
  C(std::atan(a));
  C(std::ceil(a));
  C(std::cos(a));
  C(std::cosh(a));
  C(std::exp(a));
  C(std::fabs(a));
  C(std::floor(a));
  C(std::log(a));
  C(std::log10(a));
  C(std::sin(a));
  C(std::sinh(a));
  C(std::sqrt(a));
  C(std::tan(a));
  C(std::tanh(a));
  C(std::acosh(b));
  C(std::asinh(a));
  C(std::atanh(a));
  C(std::cbrt(a));
  C(std::erf(a));
  C(std::erfc(a));
  C(std::exp2(a));
  C(std::expm1(a));
  C(std::lgamma(a));
  C(std::log1p(a));
  C(std::log2(a));
  C(std::logb(a));
  C(std::nearbyint(a));
  C(std::rint(a));
  C(std::round(a));
  C(std::tgamma(a));
  C(std::trunc(a));
  C(std::abs(a));
  C(std::atan2(b, a));
  C(std::fmod(b, a));
  C(std::pow(b, a));
  C(std::copysign(b, a));
  C(std::fdim(b, a));
  C(std::fmax(b, a));
  C(std::fmin(b, a));
  C(std::hypot(b, a));
  C(std::nextafter(b, a));
  C(std::remainder(b, a));
  C(std::fma(a, b, a));
  C(std::hypot(a, b, a));
  C(std::lerp(a, b, a));
  C(std::ldexp(a, 3));
  C(std::scalbn(a, 2));
  C(std::scalbln(a, 2L));
  C(std::ilogb(b));
  C(std::lrint(b));
  C(std::llrint(b));
  C(std::lround(b));
  C(std::llround(b));
  int e;
  C(std::frexp(b, &e));
  C(e);
  F ip;
  C(std::modf(b, &ip));
  C(ip);
  C(std::remquo(b, a, &e));
  printf("%d%d%d%d%d%d %d%d%d%d%d%d\n", (int)std::isnan(a), (int)std::isinf(a),
         (int)std::isfinite(a), (int)std::isnormal(a), (int)std::signbit(-a),
         (int)(std::fpclassify(a) == FP_NORMAL), (int)std::isgreater(a, b), (int)std::isless(a, b),
         (int)std::islessequal(a, b), (int)std::isgreaterequal(a, b), (int)std::islessgreater(a, b),
         (int)std::isunordered(a, b));
}
