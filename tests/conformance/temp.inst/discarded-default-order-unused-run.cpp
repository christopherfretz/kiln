// [stmt.if], [temp.inst] (WP-6856). This constructor default is used
// only in the discarded statement. Neither clang starts a variable here.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6856, the non-dependent template argument starts v<2>
extern "C" int printf(const char *, ...);
int start(int i) { printf("%d ", i); return i; }
template <int N> int v = start(N);
template <int *> struct A { int x = 1; };
template <int M> struct S { S(int, int = A<&v<2>>{}.x) {} };
int main() { if constexpr (false) { S<9> s(1); } }
