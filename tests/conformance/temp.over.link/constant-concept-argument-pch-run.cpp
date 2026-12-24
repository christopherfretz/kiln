// [temp.over.link]/6: templates declared in a precompiled header with a
// constant concept argument are defined by the same heads in the consumer
// (WP-6030).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/constant-concept-argument.h
//@ stdout: 1 2 3 4 5 6 7
template <Small<4> T> int f(T) { return 1; }
template <class T> requires Small<T, 4> int g(T) { return 2; }
int h(Small<4> auto) { return 3; }
template <class T> Small<4> auto r(T) { return 4; }
template <Small<4> auto V> int w() { return 7; }
template <Small<4> T> int C<T>::m() { return 5; }
template <Small<4> T> template <Small<1> U> int C<T>::n(U) { return 6; }

extern "C" int printf(const char *, ...);
int main() {
  C<int> c;
  printf("%d %d %d %d %d %d %d\n", f(0), g(0), h(0), r(0), c.m(), c.n('a'), w<1>());
}
