//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-missing-declarations
//@ xfail(kiln): WP-6832, the enumerator conflicts with the function but is accepted
//@ strict-diags
//@ diag: 11:8 error "redefinition of 'h'"
//@ diag: 10:16 note "previous definition is here"
extern "C" void f() { int h(int); }
namespace a {
extern "C" int h(int);
enum { h };
}
