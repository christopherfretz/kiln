// A program that uses <complex> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: (2.6561,-0.578072)(0,2)(1,0)
#include <cstdio>
#include <complex>
#include <sstream>
int main() {
  std::complex<double> a(1, 2);
  auto b = std::exp(a) * std::conj(a) / a;
  auto c = std::pow(std::complex<float>(1, 1), 2);
  std::ostringstream o;
  o << b << c << std::polar(1.0L);
  puts(o.str().c_str());
}
