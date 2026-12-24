// An opaque enumeration whose definition carries `aligned`: clang 22 gives
// the type the definition's alignment, also when an array of it was named
// before, or its alignment read (clang 19 and GCC keep that first answer:
// opaque-enumeration-aligned-by-definition-19.cpp).
//@ std: c++20
//@ requires: clang>=22
//@ expect: run
//@ stdout: 8 1 8 | 8 1 8 | 8 1 16
#include <cstdio>
enum E : char;
constexpr E *ep = nullptr;
static_assert(ep == nullptr);
enum F : char;
constexpr F (*fp)[3] = nullptr;
static_assert(fp == nullptr);
enum G : char;
static_assert(alignof(G) == 1);
enum __attribute__((aligned(8))) E : char { X };
enum __attribute__((aligned(8))) F : char { Y };
enum __attribute__((aligned(8))) G : char { Z };
struct S { char c; G g; };
template <class T> constexpr int align = alignof(T);
int main() {
  std::printf("%zu %zu %d | ", alignof(E), sizeof(E), align<E>);
  std::printf("%zu %zu %d | ", alignof(F), sizeof(F), align<F>);
  std::printf("%zu %zu %zu\n", alignof(G), sizeof(G), sizeof(S));
}
