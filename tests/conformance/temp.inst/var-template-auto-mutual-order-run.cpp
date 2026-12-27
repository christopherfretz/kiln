//@ expect: run
//@ std: c++20
//@ stdout: s1 s2 main
// WP-6004: two variable templates whose initializers name each other. The use
// of `a<int>` queues it; `b<int>`, which is instantiated at the end of the unit,
// names `a<int>` again, and `a<int>` starts before it, as with clang 19/22 (g++
// rejects `a`, whose type is not deduced yet there).
extern "C" int printf(const char *, ...);
inline int e(int i) {
  printf("s%d ", i);
  return i;
}
inline int reg(const volatile void *) { return 1; }
template <class T> extern int b;
template <class T> inline auto a = reg(&b<T>) + e(1);
template <class T> int b = reg(&a<T>) + e(2);
int u() { return a<int>; }
int main() { printf("main\n"); }
