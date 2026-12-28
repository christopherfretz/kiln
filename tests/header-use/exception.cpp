// A program that uses <exception> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: out
//@ stdout: in
//@ stdout: 3
#include <cstdio>
#include <exception>
#include <stdexcept>
int main() {
  try {
    try {
      throw std::runtime_error("in");
    } catch (...) {
      std::throw_with_nested(std::logic_error("out"));
    }
  } catch (std::exception &e) {
    puts(e.what());
    try {
      std::rethrow_if_nested(e);
    } catch (std::exception &f) {
      puts(f.what());
    }
  }
  auto q = std::make_exception_ptr(3);
  try {
    std::rethrow_exception(q);
  } catch (int i) {
    printf("%d\n", i);
  }
}
