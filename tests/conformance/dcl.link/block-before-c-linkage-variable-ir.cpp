//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-6832, the load names a::x instead of the C variable x
extern "C" { inline int f() { extern int x; return x; } }
namespace a {
extern "C" { extern int x; }
int g() { extern int x; return x; }
}
