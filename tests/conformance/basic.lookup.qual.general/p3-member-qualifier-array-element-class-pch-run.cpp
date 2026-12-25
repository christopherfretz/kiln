// p3-member-qualifier-array-element-class-run.cpp with the templates in a precompiled
// header: the instantiation is here, and instantiates the class of the array's elements
// before it looks `N` up (WP-6189).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/member-qualifier-array-element-class.h
//@ stdout: 22 2
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 2; } };
struct X : B1, B2 { struct N { using B = B2; }; };
int main() { printf("%d %d\n", Twice<X>().f(), qualified<X>()); }
