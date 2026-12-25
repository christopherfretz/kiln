//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 main 2 3 5
// WP-6511: the type comes from the initializer as a class template's deduced
// arguments. What the initializer reads starts first.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <class T> struct Box {
  T i;
  Box(T i) : i(e(i)) {}
};
template <class T> inline Box v = Box(1);
template <class T> inline Box w = Box(v<T>.i + 1);
template <class T> struct S {
  static inline Box member = Box(w<T>.i + 1);
  static inline const Box known = Box(4);
};
template <class T> inline const Box r = Box(S<T>::known.i + 1);
int q() { return w<int>.i; }
int m() { return S<int>::member.i; }
int k() { return r<int>.i; }
int main() {
  printf("main ");
  printf("%d %d %d\n", q(), m(), k());
}
