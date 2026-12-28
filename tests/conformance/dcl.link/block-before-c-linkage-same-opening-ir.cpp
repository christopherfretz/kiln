//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-6832, g loads a::h instead of the C variable h
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h;
int g() { extern int h; return h; } }
