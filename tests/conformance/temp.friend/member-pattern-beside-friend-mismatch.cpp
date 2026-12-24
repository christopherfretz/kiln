// [class.friend]/1, [class.access]/6: a template that cannot look like the
// befriended function (another number of parameters, another non-dependent
// parameter or return type, another name, class or namespace) is no friend, and
// clang reports its private uses at the definition, never instantiated
// (WP-6009). g++ waits for an instantiation.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 55:48 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 56:49 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 57:44 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 58:43 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 59:49 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 60:43 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 61:48 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 62:47 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 63:47 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
//@ diag: 64:50 error "'p' is a private member of 'Z'"
//@ diag: 45:24 note "implicitly declared private here"
struct F {
  template<class U> int f(U, int); int f(int);
  template<class U> int g(U, long); int g(int, int);
  template<class U> long h(U); int h(int);
  template<class U> int i(U); int j(int);
  template<class... U> int k(U...); int k(int, int);
};
struct G : F { template<class U> int j(U); };
template<class U> int free1(U*, U);
template<class U> int free2(long);
int free1(int);
int free2(int);
namespace n { template<class U> int free3(U); }
int free3(int);
template<class T> struct C { int free3(T); };
class Z {
  static constexpr int p = 5;
  friend int F::f(int);
  friend int F::g(int, int);
  friend int F::h(int);
  friend int F::j(int);
  friend int F::k(int, int);
  friend int free1(int);
  friend int free2(int);
  friend int free3(int);
};
template<class U> int F::f(U, int) { return Z::p; }
template<class U> int F::g(U, long) { return Z::p; }
template<class U> long F::h(U) { return Z::p; }
template<class U> int F::i(U) { return Z::p; }
template<class... U> int F::k(U...) { return Z::p; }
template<class U> int G::j(U) { return Z::p; }
template<class U> int free1(U*, U) { return Z::p; }
template<class U> int free2(long) { return Z::p; }
template<class U> int n::free3(U) { return Z::p; }
template<class T> int C<T>::free3(T) { return Z::p; }
