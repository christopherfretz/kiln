//@ expect: run
//@ std: c++20
//@ stdout: f
//@ stdout: g
//@ xfail(kiln): WP-6832, the call to app::puts fails to link
extern "C" {
inline int f() { int puts(const char *); return puts("f"); }
}
namespace app {
extern "C" int puts(const char *);
int g() { int puts(const char *); return puts("g"); }
}
int main() { return f() + app::g() < 0; }
