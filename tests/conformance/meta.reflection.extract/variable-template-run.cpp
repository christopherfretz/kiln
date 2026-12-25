//@ expect: run
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): no reflection
// WP-5674: a variable template specialization that a reflection query in a
// template names is instantiated, and so initialized, although the query is
// evaluated once, at the template's definition, where nothing is dependent.
#include "kiln_meta.h"
#include "kiln_meta_queries.h"
using namespace std::meta;
int made[4];
struct T { int id; T(int n) : id(n) { made[n] = 1; } };
template<int N> T v = T(N);
template<class U> int object() { constexpr auto r = object_of(^^v<1>); return 1; }
template<class U> int value() { return extract<T &>(^^v<2>).id; }
template<class U> int unused() { return extract<T &>(^^v<3>).id; }
int main() {
  if (object<int>() != 1 || value<int>() != 2) return 1;
  return made[1] == 1 && made[2] == 1 ? 0 : 2;
}
