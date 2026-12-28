// A program that uses <cxxabi.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 0 std::vector<int, std::allocator<int> >
//@ stdout: 1
//@ stdout: i
#include <cstdio>
#include <cxxabi.h>
#include <typeinfo>
#include <cstdlib>
#include <vector>
struct B {
  virtual ~B() {}
};
struct D : B {};
int main() {
  int st;
  char *s = abi::__cxa_demangle(typeid(std::vector<int>).name(), 0, 0, &st);
  printf("%d %s\n", st, s);
  std::free(s);
  D d;
  auto *si = dynamic_cast<const abi::__si_class_type_info *>(&typeid(d));
  printf("%d\n", (int)(*si->__base_type == typeid(B)));
  try {
    throw 3;
  } catch (...) {
    printf("%s\n", abi::__cxa_current_exception_type()->name());
  }
}
