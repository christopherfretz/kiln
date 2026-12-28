//@ expect: run
//@ std: c++20
//@ stdout: 3
//@ xfail(kiln): WP-6832, the template calls i::h instead of j::h
extern "C" int printf(const char *, ...);
namespace a {
inline namespace i {
inline namespace j { int f() { int h(int); return h(1); } }
int h(int) { return 1; }
inline namespace j { int h(int) { return 3; } }
}
template <class T> int k(T) { int h(int); return h(1); }
}
int main() { printf("%d\n", a::k(0)); }
