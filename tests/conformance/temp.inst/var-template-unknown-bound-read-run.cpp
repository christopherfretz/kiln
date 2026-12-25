//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 main 3 7
// WP-6511: an array takes its bound from the initializer. What an initializer
// reads starts first.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <class T> inline int v[] = {e(1), e(2)};
template <class T> inline auto w = v<T>[1] + 1;
template <class T> struct S {
  static inline int member[] = {e(3), e(4)};
};
template <class T> inline auto r = S<T>::member[1] + w<T>;
int q() { return w<int>; }
int m() { return r<int>; }
int main() {
  printf("main ");
  printf("%d %d\n", q(), m());
}
