//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6832, the block declaration of x is rejected for conflicting linkage
extern "C" { namespace b { void f() { extern int x; } } }
extern "C" int x;
int g() { extern int x; return x; }
