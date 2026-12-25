// A program that uses <concepts> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 123 1 1
#include <cstdio>
#include <concepts>
#include <iterator>
#include <string>
template <std::integral T> int f(T) { return 1; }
template <std::floating_point T> int f(T) { return 2; }
template <class T>
  requires std::regular<T> && (!std::integral<T> && !std::floating_point<T>)
int f(T) {
  return 3;
}
int main() {
  std::string s, t = "a";
  std::ranges::swap(s, t);
  printf("%d%d%d %d %d\n", f(1), f(1.0), f(s), (int)std::invocable<decltype([](int) {}), int>,
         (int)std::common_reference_with<int &, const int &>);
}
