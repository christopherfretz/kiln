//@ expect: run
//@ std: c++20
//@ stdout: 1
//@ xfail(kiln): WP-6832, the template calls undefined a::h instead of a::i::h
extern "C" int printf(const char *, ...);
namespace a {
inline namespace i {
void f() { int h(int); }
int h(int) { return 1; }
}
}
namespace a {
template<class T> int k(T) { int h(int); return h(1); }
}
int main() { printf("%d\n", a::k(0)); }
