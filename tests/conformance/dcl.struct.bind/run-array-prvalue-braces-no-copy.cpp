// [dcl.struct.bind]/1: `auto [a, b]{x};` with an array prvalue `x` makes the
// array once, as `= x` does (WP-6319). clang 22 does the same; clang 19 rejects
// this form, GCC 14 and 16.1 copy the elements.
//@ expect: run
//@ std: c++17
//@ skip(clang): clang 19 initializes each element from the whole array
//@ stdout: literal: +1 +2 [1 2] -2 -1
//@ stdout: list: +1 +2 [1 2] -2 -1
//@ stdout: no copy constructor: [3 4]
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  ~C() { printf(" -%d", v); }
};
struct Quiet {
  int v;
  Quiet(int x) : v(x) {}
  Quiet(const Quiet &) = delete;
};
typedef C Two[2];
int main() {
  printf("literal:");
  {
    auto [a, b]{(C[2]){1, 2}};
    printf(" [%d %d]", a.v, b.v);
  }
  printf("\nlist:");
  {
    auto [a, b]{Two{1, 2}};
    printf(" [%d %d]", a.v, b.v);
  }
  auto [a, b]{(Quiet[2]){3, 4}};
  printf("\nno copy constructor: [%d %d]\n", a.v, b.v);
}
