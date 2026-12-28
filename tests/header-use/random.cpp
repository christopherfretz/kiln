// A program that uses <random> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 111111
//@ stdout: 1271135913 15039276
#include <cstdio>
#include <random>
int main() {
  std::mt19937_64 g(5);
  std::uniform_real_distribution<> u(0, 1);
  std::normal_distribution<float> n;
  std::discrete_distribution<> d{1, 2};
  std::piecewise_linear_distribution<> w;
  std::seed_seq s{1, 2};
  std::minstd_rand r(s);
  std::poisson_distribution<> po(3);
  std::binomial_distribution<> bi(4, .5);
  // Which values a distribution draws is the library's choice; their range is not.
  double a = u(g);
  float b = n(g);
  int c = d(g);
  double e = w(g);
  int f = po(r);
  int h = bi(r);
  printf("%d%d%d%d%d%d\n", (int)(a >= 0 && a < 1), (int)(b == b), (int)(c == 0 || c == 1),
         (int)(e >= 0 && e <= 1), (int)(f >= 0), (int)(h >= 0 && h <= 4));
  std::shuffle_order_engine<std::minstd_rand, 16> so;
  std::ranlux24 rl;
  printf("%u %u\n", (unsigned)so(), (unsigned)rl());
}
