// WP-4543: namespace-qualified variable template redeclarations see
// both the namespace's own declarations and its inline namespace set.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 26:28 warning "extra qualification on member 'vt'"
//@ diag: 26:28 error "redefinition of 'vt' as different kind of symbol"
//@ diag: 24:25 note "previous definition is here"
//@ diag: 33:26 error "redefinition of 'vt' as different kind of symbol"
//@ diag: 30:53 note "previous definition is here"
//@ diag: 38:28 warning "extra qualification on member 'vt'"
//@ diag: 38:28 error "redefinition of 'vt' as different kind of symbol"
//@ diag: 36:25 note "previous definition is here"
//@ diag: 44:14 warning "extra qualification on member 'v'"
//@ diag: 44:14 error "redefinition of 'v' as different kind of symbol"
//@ diag: 42:7 note "previous definition is here"
//@ diag: 50:17 warning "extra qualification on member 'f'"
//@ diag: 50:17 error "redefinition of 'f'"
//@ diag: 48:7 note "previous definition is here"
//@ diag: 56:43 warning "extra qualification on member 'f'"
//@ diag: 56:43 error "redefinition of 'f'"
//@ diag: 54:25 note "previous definition is here"
namespace N {
  template<class T> int vt = 13;
  inline namespace I { template<class T> extern int vt; }
  template<class T> int N::vt = 7;
}

namespace A {
  inline namespace I { template<class T> extern int vt; }
  template<class T> extern int vt;
}
template<class T> int A::vt = 7;

namespace M {
  template<class T> int vt = 13;
  inline namespace I { extern int vt; }
  template<class T> int M::vt = 7;
}

namespace Plain {
  int v = 13;
  inline namespace I { extern int v; }
  int Plain::v = 7;
}

namespace Function {
  int f(int) { return 13; }
  inline namespace I { int f(int); }
  int Function::f(int) { return 7; }
}

namespace FunctionTemplate {
  template<class T> int f(T) { return 13; }
  inline namespace I { template<class T> int f(T); }
  template<class T> int FunctionTemplate::f(T) { return 7; }
}

// A single declaration through an inline namespace still gets defined.
namespace B { inline namespace I { template<class T> extern int vt; } }
template<class T> int B::vt = 7;
int use() { return B::I::vt<int>; }
