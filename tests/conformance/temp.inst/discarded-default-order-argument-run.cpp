// [basic.start.dynamic]/1 (WP-6856). In this braced initialization,
// clang 22 starts 1 2 3 and kiln starts 1 3 2. At level 19 clang starts
// 1 3 and kiln starts 1 2 3, as on main.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6856, the address used as a template argument starts last at 22 and also starts at 19
extern "C" int printf(const char *, ...);
int start(int i) { printf("%d ", i); return i; }
template <int N> int v = start(N);
template <int *> struct A { int x = 1; };
template <int M> struct S { int x; int a = v<1> + A<&v<2>>{}.x + v<3>; };
inline int d() { if constexpr (false) (void)S<9>{1}; return 0; }
int main() { (void)S<9>{1}; }
