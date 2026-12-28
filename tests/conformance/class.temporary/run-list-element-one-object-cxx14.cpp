// [class.copy]/31.3 before C++17: `C{y}` and `(C){y}` with a prvalue `y` copy
// `y`, and the copy may be left out. kiln leaves it out, as GCC; clang makes it
// (docs/status/deviations.md, WP-6319).
//@ expect: run
//@ std: c++14
//@ skip(clang): makes the copy that [class.copy]/31.3 allows to leave out
//@ stdout: list: +2 -2
//@ stdout: compound literal: +2 -2
//@ stdout: array compound literal: +2 -2
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
int main() {
  printf("list:");
  C{C(2)};
  printf("\ncompound literal:");
  (C){C(2)};
  printf("\narray compound literal:");
  (C[1]){(C){C(2)}};
  printf("\n");
}
