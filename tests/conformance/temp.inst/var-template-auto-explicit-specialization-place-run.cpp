//@ expect: run
//@ std: c++20
//@ stdout: 2 5 main
// WP-6004: an explicit specialization is an ordinary variable and starts at its
// place ([basic.start.dynamic]/1), not where it is read.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <class T> inline const auto v = e(1);
template <> const auto v<int> = e(2);
int b = e(5);
int c = v<int>;
int main() { printf("main\n"); }
