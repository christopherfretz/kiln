// A program that uses <any> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: bad any_cast
//@ stdout: x
#include <cstdio>
#include <any>
#include <string>
int main() {
  std::any a = std::make_any<std::string>("x");
  try {
    std::any_cast<int>(a);
  } catch (std::bad_any_cast &e) {
    puts(e.what());
  }
  printf("%s\n", std::any_cast<std::string>(a).c_str());
}
