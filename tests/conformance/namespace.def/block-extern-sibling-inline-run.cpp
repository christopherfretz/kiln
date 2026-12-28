//@ expect: run
//@ std: c++20
//@ stdout: 3
//@ skip(clang): Clang calls an undefined a::h and the program does not link
//@ xfail(kiln): WP-6832, the later block calls j::h instead of i::h
extern "C" int printf(const char *, ...);
namespace a {
inline namespace j { int h(int) { return 1; } }
inline namespace i {
int f() { int h(int); return h(1); }
int h(int) { return 3; }
}
int k(int) { int h(int); return h(1); }
}
int main() { printf("%d\n", a::k(0)); }
