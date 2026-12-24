// The default argument a redeclaration after the using-declaration adds
// makes a second function viable in a call with one argument
// ([over.match.viable]/2.3.2), and the call is ambiguous. In a template
// defined after the redeclaration this holds for every kind of argument.
// clang keeps the declaration the using-declaration named and accepts all
// seven; GCC 13, 14 and 16.1 reject every one (WP-5941).
//@ expect: compile-fail
//@ diag: 26:37 error "call to member function 'k' is ambiguous"
//@ diag: 27:30 error "call to member function 'k' is ambiguous"
//@ diag: 28:33 error "call to member function 'k' is ambiguous"
//@ diag: 29:31 error "call to member function 'k' is ambiguous"
//@ diag: 30:30 error "call to member function 'k' is ambiguous"
//@ diag: 31:30 error "call to member function 'm' is ambiguous"
//@ diag: 32:31 error "call to member function 'm' is ambiguous"
//@ std: c++20
//@ skip(clang): clang does not see the default argument
// clang-format off
struct B { int m(int, int); int m(long); };
struct D : B { using B::m; };
struct K { int k(const void *, int); int k(const void *, ...); };
struct E : K { using K::k; };
int B::m(int, int b = 5) { return b; }
int K::k(const void *, int b = 5) { return b; }
template <class T> struct X {
  X *next;
  int pointer(T *p) { E e; return e.k(p); }
  int self() { E e; return e.k(this); }
  int address() { E e; return e.k(&*this); }
  int field() { E e; return e.k(next); }
  int null() { E e; return e.k(nullptr); }
  int size() { D d; return d.m(sizeof(X)); }
  int value() { D d; return d.m(sizeof(T) * 0); }
};
template struct X<int>;
