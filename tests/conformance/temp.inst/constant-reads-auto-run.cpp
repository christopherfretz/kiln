//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 | 1 2 3 | 1 2 3 | 1 | 1 2 3 | 1 2 3
//@ skip(clang): clang 19/22 print 1 1 2 | 1 1 1 | 1 1 1 | 0 | 1 2 1 | 1 2 1
// WP-6004: a variable that may be constant starts where it is first referenced,
// an `auto` one at the end of the unit. Where the initializer of the first names
// an `auto` variable template specialization, that one starts before it, as with
// g++ 14/16.1; clang leaves it at the end, and the constant reads 0. The standard
// leaves the order open ([basic.start.dynamic]/1; docs/status/deviations.md).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }

// The reader is a static data member.
template <class T> inline auto a = e(1);
template <class T> struct B { static inline const auto b = a<T> + 1; };
template <class T> inline auto c = B<T>::b + 1;
int u1() { return a<int>; }
int p1() { return B<int>::b; }
int q1() { return c<int>; }

// The reader is read by a constant member, which is used first.
template <int I> inline auto a2 = e(1);
template <int I> inline const auto b2 = a2<I> + 1;
template <int I> struct C2 { static inline const auto c = b2<I> + 1; };
int u2() { return a2<2>; }
int q2() { return C2<2>::c; }
int p2() { return b2<2>; }
template <int I> struct C3 { static inline const int c = b2<I> + 1; };
int u3() { return a2<3>; }
int q3() { return C3<3>::c; }
int p3() { return b2<3>; }

// What it reads was named before, for its type only.
template <int I> inline const int written = a2<I>;
using Named = decltype(a2<4>);
int reads_named() { return written<4>; }

// The `auto` one has no side effect and is handed over again at the end of the
// unit. It reads a member, and one that waits for the end of the unit itself.
template <class T> struct A5 { static inline const auto a = e(1); };
template <class T> inline auto b5 = A5<T>::a + 1;
template <class T> inline const auto c5 = b5<T> + 1;
int u5() { return A5<int>::a; }
int p5() { return b5<int>; }
int q5() { return c5<int>; }
template <class T> struct A6 { static inline int a = e(1); };
template <class T> inline auto b6 = A6<T>::a + 1;
template <class T> inline const auto c6 = b6<T> + 1;
int q6() { return c6<int>; }
int p6() { return b6<int>; }
int u6() { return A6<int>::a; }

int main() {
  printf("%d %d %d | ", u1(), p1(), q1());
  printf("%d %d %d | %d %d %d | ", u2(), p2(), q2(), u3(), p3(), q3());
  printf("%d | %d %d %d | ", reads_named(), u5(), p5(), q5());
  printf("%d %d %d\n", u6(), p6(), q6());
}
