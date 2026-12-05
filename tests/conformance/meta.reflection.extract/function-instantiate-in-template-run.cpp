// [meta.reflection.extract], [temp.inst]/5: extracting the address of
// a concrete function specialization from a nondependent expression in
// a template must instantiate the function even while parsing the pattern.
//@ std: c++26
//@ expect: run
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ strict-diags
#include <meta>

template <int N> int plain() { return N + 5; }

template <class T> int user() {
  constexpr auto p = std::meta::extract<int (*)()>(^^plain<3>);
  return p();
}

int main() { return user<int>() == 8 ? 0 : 1; }
