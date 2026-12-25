//@ expect: run
//@ std: c++20
//@ args: -ftemplate-depth=5000
//@ stdout: 2002
//@ skip(clang): clang 19/22 print 1 (constant-reads-auto-run.cpp)
// WP-6004: 2000 `auto` specializations, each read by the next, start before the
// constant that reads the last one.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <int N> inline auto a = e(1) + a<N - 1>;
template <> inline auto a<0> = e(1);
template <int N> inline const auto b = a<N> + 1;
int read() { return b<2000>; }
int main() { printf("%d\n", read()); }
