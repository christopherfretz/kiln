//@ expect: run
//@ std: c++20
//@ stdout: 1
// WP-6511: `w` reads `v`, and `v` starts first. A later or no start of `v` prints 0.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> inline auto v = e(1);
template <class T> inline auto w = v<T>;
int q() { return w<int>; }
int main() { printf("%d\n", q()); }
