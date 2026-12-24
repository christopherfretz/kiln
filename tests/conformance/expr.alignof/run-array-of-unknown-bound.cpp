// [expr.alignof]/3: the alignment of an array type, of unknown bound too,
// is its element type's, in a constant, a template argument, a dependent
// operand, a reference and the type of a flexible array member; over an
// element with an `aligned` attribute, a vector, `_BitInt` or a class
// completed later. A typedef of the array with `aligned` has its own.
//@ std: c++20
//@ expect: run
//@ stdout: 4 8 8 32 4 | 32 2 16 8 16 | 4 8 1 8 | 4 8 32 4 | 32 64 1 0 | 8 16
#include <cstdio>
#include <new>
struct alignas(32) A { char c; };
struct Later;
constexpr Later (*lp)[] = nullptr;
constexpr Later (*lp2)[][3] = nullptr;
struct Later { double d; };
struct Flex { int n; double d[]; };
typedef int Over[] __attribute__((aligned(32)));
typedef int Low __attribute__((aligned(2)));
typedef float V4 __attribute__((vector_size(16)));
template <class T> constexpr unsigned long align = alignof(T);
template <class T> unsigned long elem() { return alignof(T[]); }
template <unsigned long N> struct Num { static unsigned long get() { return N; } };
template <class T> using Unbounded = T[];
struct Padded { alignas(A[]) char c; };
struct Stricter { alignas(long[]) alignas(16) int i; };
unsigned long asked;
void *operator new(decltype(sizeof 0) n, std::align_val_t a) {
  asked = (unsigned long)a;
  return ::operator new(n + 64);
}
void operator delete(void *p, std::align_val_t) noexcept { ::operator delete(p); }
void operator delete(void *p, decltype(sizeof 0), std::align_val_t) noexcept {
  ::operator delete(p);
}
int main() {
  static_assert(alignof(int[]) == 4 && alignof(int[][3]) == 4 && alignof(A[]) == 32);
  static_assert(alignof(Over) == 32 && alignof(Low[]) == 2 && alignof(const Over) == 32);
  static_assert(__is_same(Num<alignof(Over)>, Num<32>) && __is_same(Num<alignof(Low[])>, Num<2>));
  std::printf("%zu %zu %zu %zu %zu | ", alignof(int[]), alignof(double[][2]), alignof(Later[]),
              alignof(const volatile A[]), alignof(int (&)[]));
  std::printf("%zu %zu %zu %zu %zu | ", alignof(Over), alignof(Low[]), alignof(V4[]),
              alignof(_BitInt(200)[][2]), alignof(long double[]));
  int(*p)[] = nullptr;
  std::printf("%zu %zu %zu %zu | ", __alignof__(*p), alignof(decltype(Flex::d)), alignof(char[]),
              alignof(Later[][3]));
  std::printf("%lu %lu %lu %lu | ", align<int[]>, elem<double>(), Num<alignof(Unbounded<A>)>::get(),
              [](auto x) { return alignof(decltype(x)[]); }(1));
  void *q = operator new(1, std::align_val_t(alignof(Unbounded<A>)));
  std::printf("%lu %d %d ", asked, int(__builtin_align_up(33, alignof(A[]))),
              __builtin_is_aligned(64, alignof(A[])));
  std::printf("%d | ", __builtin_is_aligned(16, alignof(A[])));
  operator delete(q, std::align_val_t(alignof(A[])));
  std::printf("%zu %zu\n", alignof(void (*[])()), alignof(Stricter) + alignof(Padded) - 32);
}
