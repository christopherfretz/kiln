// A program that uses <experimental/any> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: q 1
#include <cstdio>
#include <experimental/any>
#include <string>
int main() {
  namespace x = std::experimental;
  x::any a = 3;
  a = std::string("q");
  printf("%s %d\n", x::any_cast<std::string &>(a).c_str(), x::any_cast<int>(&a) == nullptr);
}
