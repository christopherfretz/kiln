//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-6832, the call names a::h instead of the C function h
extern "C" void f() { int h(int); }
namespace a {
extern "C" int h(int);
int g() { int h(int); return h(1); }
}
