//@ expect: run
//@ std: c++20
//@ stdout: 2 3 3 | 2 3 3 | 2 3 3 | 2 3 4 3 | 3 2
//@ skip(clang): clang 19/22 print 2 1 3 | 2 1 3 | 2 1 3 | 2 1 2 3 | 1 1, see below
// WP-6004: a second variable that the end of the unit starts reads the constant
// `b`. Clang then moves `b` behind it, and the first, `c`, has read 0. Here `b`
// stays before the first variable that reads it, as with g++ 14/16.1. The standard
// leaves the order open ([basic.start.dynamic]/1; docs/status/deviations.md).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <int I> inline auto a = e(1);
template <int I> inline const auto b = a<I> + 1;
template <int I> inline int c = b<I> + 1;
template <int I> inline int d = b<I> + 1;
template <int I> inline auto deduced = b<I> + 1;
template <int I> int in_template() { return b<I>; }

int u1() { return a<1>; }
int p1() { return b<1>; }
int q1() { return c<1>; }
int s1() { return d<1>; }

int u2() { return a<2>; }
int p2() { return b<2>; }
int q2() { return deduced<2>; }
int s2() { return d<2>; }

// A function template instantiated at the end.
int u3() { return a<3>; }
int p3() { return b<3>; }
int q3() { return c<3>; }
int r3() { return in_template<3>(); }

// A constant that reads the constant.
template <int I> inline const auto bb = b<I> + 1;
template <int I> inline int cc = bb<I> + 1;
int u4() { return a<4>; }
int p4() { return b<4>; }
int pp4() { return bb<4>; }
int q4() { return cc<4>; }
int s4() { return d<4>; }

// Used after its reader, which is a constant, too.
template <int I> inline const auto reader = b<I> + 1;
int q5() { return reader<5>; }
int p5() { return b<5>; }

int main() {
  printf("%d %d %d | %d %d %d | ", p1(), q1(), s1(), p2(), q2(), s2());
  printf("%d %d %d | ", p3(), q3(), r3() + 1);
  printf("%d %d %d %d | ", p4(), pp4(), q4(), s4());
  printf("%d %d\n", q5(), p5());
}
