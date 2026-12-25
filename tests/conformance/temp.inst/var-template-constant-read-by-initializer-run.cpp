//@ expect: run
//@ std: c++20
//@ stdout: 1 1 1 1 1
// A constant that only another variable's initializer reads starts before it, as
// with clang 19/22 and g++ 14/16.1 (each read 0): Sema hands it over at the
// reference the initializer is instantiated for (WP-6004; the rest is WP-6666).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> inline const int v = e(1);
template <class T> inline const int w = v<T>;
template <class T> struct S {
  static inline const int m = e(1);
  static inline const auto &r = m;
};
template <class T> inline const int x = S<T>::m;
template <class T> inline int y = S<T>::r;
template <class T> struct Q { static inline const int a = S<T>::m; };
template <class T> inline auto z = S<T>::m;
int main() { printf("%d %d %d %d %d\n", w<int>, x<char>, y<short>, Q<long>::a, z<unsigned>); }
