// A program that uses <limits> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 2147483647 2.22045e-16 18 -9223372036854775808 1
#include <cstdio>
#include <limits>
int main() {
  printf("%d %g %d %ld %d\n", std::numeric_limits<int>::max(),
         std::numeric_limits<double>::epsilon(), std::numeric_limits<long double>::digits10,
         std::numeric_limits<long>::min(), (int)std::numeric_limits<char>::is_signed);
}
