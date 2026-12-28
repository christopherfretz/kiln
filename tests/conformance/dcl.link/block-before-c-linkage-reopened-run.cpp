//@ expect: run
//@ std: c++20
//@ stdout: 9
//@ unit: Inputs/block-before-c-linkage-reopened.cpp
//@ skip(clang): Clang also references a::h after reopening a
//@ xfail(kiln): WP-6832, the reference to a::h fails to link after reopening a
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h; }
namespace a { int g() { extern int h; return h; } }
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", a::g()); }
