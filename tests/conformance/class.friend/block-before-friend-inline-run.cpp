//@ expect: run
//@ std: c++20
//@ stdout: 2
//@ xfail(kiln): WP-6832, the two definitions of different functions are rejected as a redefinition
extern "C" int printf(const char *, ...);
namespace a2 {  // no block in the inline namespace, a use in a plain function
inline namespace i { extern "C" int h2(int); }
int k() { int h2(int); return h2(1); }
struct S { friend int h2(int); };
int g() { int h2(int); return h2(1); }
int h2(int) { return 2; }
}  // namespace a2
extern "C" int h2(int) { return 1; }

int main() { printf("%d\n", a2::g()); }
