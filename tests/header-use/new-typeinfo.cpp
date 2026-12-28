// A program that uses <new> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 0 3
//@ stdout: 1 1
//@ stdout: 3
//@ stdout: 2
#include <cstdio>
#include <new>
#include <typeinfo>
#include <typeindex>
#include <initializer_list>
int main() {
  struct alignas(64) A {
    int i;
  };
  auto *q = new A{3};
  printf("%d %d\n", (int)((size_t)q % 64), q->i);
  delete q;
  struct B {
    virtual ~B() {}
  };
  struct D : B {};
  B *b = new D;
  printf("%d %d\n", (int)(typeid(*b) == typeid(D)),
         (int)(std::type_index(typeid(int)) == typeid(int)));
  delete b;
  int *z = new (std::nothrow) int(3);
  printf("%d\n", *std::launder(z));
  delete z;
  std::initializer_list<int> l{1, 2};
  printf("%zu\n", l.size());
}
