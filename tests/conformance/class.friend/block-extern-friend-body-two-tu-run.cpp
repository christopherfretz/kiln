//@ expect: run
//@ std: c++20
//@ stdout: 3 5
//@ unit: Inputs/block-extern-friend-body.cpp
//@ args: -O0
//@ skip(clang): Clang calls a::h in both k and l and prints 3 3
//@ xfail(kiln): WP-6832, the first unit also defines a::i::h, so the link fails
extern "C" int printf(const char *, ...);
namespace a {
template <class T> int k(T) { int h(int); return h(1); }
template int k(int);
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
template <class T> int l(T) { int h(int); return h(1); }
inline namespace i { int h(int); }
}
int main() { printf("%d %d\n", a::k(0), a::l(0)); }
