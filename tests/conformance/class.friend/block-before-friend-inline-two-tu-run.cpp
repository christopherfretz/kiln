//@ expect: run
//@ std: c++20
//@ stdout: 2
//@ unit: Inputs/block-before-friend-inline.cpp
//@ xfail(kiln): WP-6832, g calls the C function and prints 1
extern "C" int printf(const char *, ...);
namespace a2 {  // no block in the inline namespace, a use in a plain function
inline namespace i { extern "C" int h2(int); }
int k() { int h2(int); return h2(1); }
struct S { friend int h2(int); };
int g() { int h2(int); return h2(1); }
}  // namespace a2

int main() { printf("%d\n", a2::g()); }
