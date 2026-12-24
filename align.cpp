extern "C" int printf(const char *, ...);
struct alignas(16) A { char c[16]; };
using U = int[][4];
extern double ext[][3];
template <class T> constexpr unsigned long al = alignof(T);
alignas(double[][2]) char buf[1];
struct S { char c; alignas(int[][4]) char d; };
int main() {
  printf("%d %d %d %d %d %d %d %d %d\n", (int)alignof(int[]), (int)alignof(int[][4]), (int)alignof(A[][2]), (int)alignof(U),
         (int)__alignof__(ext), (int)al<long[][3]>, (int)al<int[][4]>, (int)sizeof(S), (int)alignof(int[][2][3]));
}
