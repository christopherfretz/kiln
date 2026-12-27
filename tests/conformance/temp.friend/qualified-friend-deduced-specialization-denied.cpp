// [temp.friend]/1.2 (WP-5992): the friend `int ::acme::f(S &);` befriends
// only the specialization its type deduces. Denied: another specialization
// of the same template, the less specialized template under partial
// ordering, the template's specialization where a non-template function of
// that type exists (it is the friend), and, in a class template, the
// specialization that another specialization of the class befriends and one
// that a friend with a non-dependent type leaves out (for a namespace as
// for a class qualifier).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 52:44 error "'n' is a private member of 'S'"
//@ diag: 43:20 note "implicitly declared private here"
//@ diag: 54:51 error "'n' is a private member of 'S'"
//@ diag: 43:20 note "implicitly declared private here"
//@ diag: 56:46 error "'n' is a private member of 'S'"
//@ diag: 43:20 note "implicitly declared private here"
//@ diag: 58:53 error "'n' is a private member of 'D<int>'"
//@ diag: 49:20 note "implicitly declared private here"
//@ diag: 60:49 error "'n' is a private member of 'D<int>'"
//@ diag: 49:20 note "implicitly declared private here"
//@ diag: 62:46 error "'n' is a private member of 'D<int>'"
//@ diag: 49:20 note "implicitly declared private here"
struct A {};
class S;
template <class U> class D;
namespace acme {
template <class T> int f(T &);
template <class T> int order(T);
template <class T> int order(T *);
int plain(S &);
template <class T> int plain(T &);
template <class T> int g(T &);
template <class T> int h(T &);
} // namespace acme
struct C {
  template <class T> int k(T &);
};
class S {
  friend int ::acme::f(S &);
  friend int ::acme::order(S *);
  friend int ::acme::plain(S &);
  static const int n = 1;
};
template <class U> class D {
  friend int ::acme::g(D &);
  friend int ::acme::h(A &);
  friend int C::k(A &);
  static const int n = 1;
};
template <> int acme::f(S &) { return S::n; }
template <> int acme::f(int &) { return S::n; }
template <> int acme::order(S *) { return S::n; }
template <> int acme::order<S *>(S *) { return S::n; }
int acme::plain(S &) { return S::n; }
template <> int acme::plain(S &) { return S::n; }
template <> int acme::g(D<int> &) { return D<int>::n; }
template <> int acme::g(D<long> &) { return D<int>::n; }
template <> int acme::h(A &) { return D<int>::n; }
template <> int acme::h(int &) { return D<int>::n; }
template <> int C::k(A &) { return D<int>::n; }
template <> int C::k(int &) { return D<int>::n; }
