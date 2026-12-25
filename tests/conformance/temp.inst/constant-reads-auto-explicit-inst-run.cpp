//@ expect: run
//@ std: c++20
//@ stdout: 2 3 | 2 3
//@ skip(clang): clang 19/22 print 1 2 | 1 2 (constant-reads-auto-run.cpp)
// WP-6004: constant-reads-auto-run.cpp for a constant that starts where it is
// explicitly instantiated.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> inline auto a = e(1);
template <class T> struct B { static inline const auto b = a<T> + 1; };
template <class T> inline int c = B<T>::b + 1;
template struct B<int>;
int p1() { return B<int>::b; }
int q1() { return c<int>; }
int p2() { return B<long>::b; }
int q2() { return c<long>; }
template struct B<long>;
int main() { printf("%d %d | %d %d\n", p1(), q1(), p2(), q2()); }
