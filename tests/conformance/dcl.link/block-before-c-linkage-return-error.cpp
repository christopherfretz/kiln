//@ expect: compile-fail
//@ std: c++20
//@ xfail(kiln): WP-6832, the incompatible return type is accepted
//@ strict-diags
//@ diag: 10:17 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 9:16 note "previous declaration is here"
extern "C" void f() { int h(int); }
namespace a {
extern "C" int h(int);
long g() { long h(int); return h(1); }
}
