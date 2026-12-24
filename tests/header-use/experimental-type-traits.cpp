// A program that uses <experimental/type_traits> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 10111
#include <cstdio>
#include <experimental/type_traits>
#include <experimental/utility>
namespace x = std::experimental;
template <class T> using fm = decltype(std::declval<T &>().f());
template <class T> using tt = typename T::t;
struct A {
  long f();
  using t = int;
};
int main() {
  printf("%d%d%d%d%d\n", (int)x::is_detected_v<fm, A>, (int)x::is_detected_v<fm, int>,
         (int)x::is_detected_exact_v<int, tt, A>,
         (int)std::is_same_v<x::detected_or_t<char, tt, int>, char>,
         (int)x::conjunction_v<std::true_type, x::negation<std::false_type>>);
}
