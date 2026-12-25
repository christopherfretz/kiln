//@ expect: run
//@ std: c++20
//@ stdout: 0 0 0 0
// WP-6511: an explicit instantiation starts where it is written, before the
// implicit instantiations its initializer reads, with `auto` as with `int`
// and as with clang 19 and 22. The standard leaves the order open
// ([basic.start.dynamic]/1); g++ 14 and 16.1 print 1 four times.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> inline auto v = e(1);
template <class T> inline auto w = v<T>;
template int w<int>;
template <class T> inline int written = v<T>;
template int written<int>;
template <class T> struct S {
  static inline auto m = v<T>;
  static inline int n = v<T>;
};
template struct S<int>;
int main() { printf("%d %d %d %d\n", w<int>, written<int>, S<int>::m, S<int>::n); }
