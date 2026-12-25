//@ expect: run
//@ std: c++20
//@ stdout: 2 3 | 2 3 | 2 2 3 | 2 2 3 | 1 1
//@ skip(clang): clang 19/22 print 1 2 | 1 2 | 1 1 2 | 1 1 2 | 1 1 (constant-reads-auto-run.cpp)
// WP-6004: where a reference at the end of the unit does not move a constant, the
// `auto` one it reads starts before it, as with g++ 14/16.1. The order is
// unspecified ([basic.start.dynamic]/1).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <int I> inline auto a = e(1);
template <int I> inline const auto b = a<I> + 1;
template <int I> inline int written = b<I> + 1;
template <int I> inline auto deduced = b<I> + 1;
template <int I> int in_template() { return b<I>; }

// The reader starts before what the constant reads.
int q1() { return written<1>; }
int u1() { return a<1>; }
int p1() { return b<1>; }

// The reader's initializer is instantiated where its type is needed, and reads the
// constant there, not at the end of the unit.
int u2() { return a<2>; }
int p2() { return b<2>; }
int q2() { return deduced<2>; }

// So the function template's reference is the last one, before `a` starts.
int r3() { return in_template<3>(); }
int u3() { return a<3>; }
int p3() { return b<3>; }
int q3() { return deduced<3>; }
int r4() { return in_template<4>(); }
int p4() { return b<4>; }
int u4() { return a<4>; }
int q4() { return deduced<4>; }

// The end of the unit reads the first constant, not the one that one reads.
template <int I> inline const int first = e(1);
template <int I> inline const auto second = first<I> * 1;
template <int I> inline int third = second<I>;
int p5() { return second<5>; }
int q5() { return third<5>; }

int main() {
  printf("%d %d | %d %d | ", p1(), q1(), p2(), q2());
  printf("%d %d %d | %d %d %d | ", r3(), p3(), q3(), r4(), p4(), q4());
  printf("%d %d\n", p5(), q5());
}
