// The clang 19 half of opaque-enumeration-aligned-by-definition.cpp: the
// alignment first asked for stays (GCC's answer too), whether an array type
// over the enumeration or `alignof` asked; one never asked for is the
// definition's.
//@ std: c++20
//@ requires: clang<22
//@ expect: run
//@ stdout: 1 1 1 | 1 1 1 | 8 1 8
#include <cstdio>
enum F : char;
constexpr F (*fp)[3] = nullptr;
static_assert(fp == nullptr);
enum G : char;
static_assert(alignof(G) == 1);
enum H : char;
enum __attribute__((aligned(8))) F : char { Y };
enum __attribute__((aligned(8))) G : char { Z };
enum __attribute__((aligned(8))) H : char { W };
template <class T> constexpr int align = alignof(T);
int main() {
  std::printf("%zu %zu %d | ", alignof(F), sizeof(F), align<F>);
  std::printf("%zu %zu %d | ", alignof(G), sizeof(G), align<G>);
  std::printf("%zu %zu %d\n", alignof(H), sizeof(H), align<H>);
}
