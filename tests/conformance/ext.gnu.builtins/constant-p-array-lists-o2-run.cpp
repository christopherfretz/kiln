// WP-5584 [dcl.init.list]. A list large enough to copy from static
// storage must still let the optimizer see the selected operand.
//@ expect: run
//@ std: c++20
//@ args: -O2
//@ stdout: 1 1 1 1 1 1 1 1 41
#include <initializer_list>
extern "C" int printf(const char *, ...);
int lt(int);
#define P __builtin_constant_p(__builtin_choose_expr(1, k, lt(k)))
struct S { int a[5]; };
using A = int[8];
int first(const int (&a)[8]) { return a[0]; }
static inline __attribute__((always_inline)) void f(int k) {
  S s = {{P, 2, 3, 4, 5}};
  S *p = new S{{P, 2, 3, 4, 5}};
  printf("%d %d %d ", s.a[0], S{{P, 2, 3, 4, 5}}.a[0], p->a[0]);
  delete p;
  const int (&r)[8] = A{P, 2, 3, 4, 5, 6, 7, 8};
  const auto &t = A{P, 2, 3, 4, 5, 6, 7, 8};
  printf("%d %d %d ", A{P, 2, 3, 4, 5, 6, 7, 8}[0], r[0], t[0]);
  std::initializer_list<int> list = {P, 2, 3, 4, 5};
  printf("%d %d %d\n", *list.begin(), first((const int[8]){P, 2, 3, 4, 5, 6, 7, 8}),
         S{{(int)P + 40, 2, 3, 4, 5}}.a[0]);
}
int main() { f(3); }
