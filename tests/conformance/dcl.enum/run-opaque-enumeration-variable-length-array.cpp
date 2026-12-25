// [EXT] `alignof` of an array of variable bound of an opaque enumeration
// follows the enumeration's definition in a constant expression (WP-5906).
//@ std: c++20
//@ skip(clang): keeps the alignment first asked for
//@ skip(gcc): ignores the attribute on the definition
//@ expect: run
//@ stdout: 818
extern "C" int printf(const char *, ...);
int f(int n) {
  enum E : char;
  typedef E V[][n];
  constexpr int a = alignof(V);
  enum __attribute__((aligned(8))) E : char { X };
  constexpr int b = alignof(V);
  return a * 10 + b + 100 * (int)alignof(E);
}
int main() { printf("%d\n", f(3)); }
