#include <cstdio>
#include <type_traits>
#include <memory>
struct alignas(16) A { int x; };
template <class T> constexpr unsigned long al = alignof(T);
int main() {
  std::printf("%zu %zu %zu %zu %zu %zu %zu\n", alignof(int[]), alignof(int[3]), alignof(A[]), alignof(double[][2]), (unsigned long)al<int[]>, std::alignment_of_v<int[]>, __alignof__(int[]));
}
