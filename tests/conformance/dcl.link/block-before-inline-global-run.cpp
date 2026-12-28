//@ expect: run
//@ std: c++20
//@ stdout: 2
//@ unit: Inputs/block-before-inline-global.cpp
//@ xfail(kiln): WP-6832, the declaration in k is rejected for conflicting linkage
extern "C" int printf(const char *, ...);
namespace b { extern "C" int g() { extern int h; return h; } }
inline namespace i {
int f() { extern int h; return h; }
int h = 2;
}
template <class T> int k(T) { extern int h; return h; }
int main() { printf("%d\n", k(0)); }
