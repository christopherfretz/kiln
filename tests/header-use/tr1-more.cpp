// A program that uses <tr1/unordered_set> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 1 0.765198 1.64493
//@ stdout: -0.125 1 1.5708
#include <cstdio>
#include <tr1/unordered_set>
#include <tr1/type_traits>
#include <tr1/complex>
#include <tr1/cmath>
#include <tr1/utility>
#include <tr1/regex>
#include <tr1/cinttypes>
int main() {
  namespace t = std::tr1;
  t::unordered_set<int> s;
  s.insert(3);
  s.insert(3);
  t::unordered_multiset<long> m(2);
  m.insert(1);
  printf("%zu %zu %d %g %g\n", s.size(), m.size(), (int)t::is_same<int, int>::value,
         t::cyl_bessel_j(0., 1.), t::riemann_zeta(2.));
  printf("%g %g %g\n", t::legendre(2u, .5), t::fabs(-1.f),
         (double)t::arg(std::complex<double>(0, 1)));
}
