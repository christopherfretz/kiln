// [namespace.memdef]/3, [basic.lookup.argdep]/4.2: a qualified friend whose
// only earlier declaration is at block scope stays invisible to ordinary and
// qualified lookup and to a call that does not associate its class. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:10 error "use of undeclared identifier 'h'"
//@ diag: 17:13 error "no member named 'h' in namespace 'n'"
//@ diag: 18:10 error "use of undeclared identifier 'k'"
namespace n {
struct A {};
void f() { int h(A, int); int k(int); }
struct S : A { friend int n::h(A, int); friend int n::k(int); };
template <class T> struct R : A { friend int n::h(A, int); };
int ok = h(S(), 1);
int u1 = h(A(), 1);
int u2 = n::h(S(), 1);
int u3 = k(1);
}
int ok = h(n::S(), 1) + h(n::R<int>(), 1);
