// [basic.lookup.general], [namespace.memdef]/3: linking a friend to an earlier
// block-scope declaration makes neither visible to name lookup outside its
// scope; argument-dependent lookup finds only the friend. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 22:19 error "use of undeclared identifier 'h'"
//@ diag: 23:21 error "no member named 'h' in the global namespace"
//@ diag: 24:21 error "no member named 'k' in the global namespace"
//@ diag: 26:19 error "use of undeclared identifier 'm'"

struct A { operator int() const; };
void f() { int h(int); int k(A); int m(A); }
struct S { friend int h(int); };
struct B : A { friend int k(A); };
struct C { A a; };
template <class T> struct R { friend int h(int); };
R<int> r;
struct D { friend int k(A); };
int adl(B);

int u1() { return h(1); }
int u2() { return ::h(1); }
int u3() { return ::k(A()); }
int u4() { return k(B()); }
int u5() { return m(A()); }
int k(A) { return 1; }
int u6() { return k(A()); }
