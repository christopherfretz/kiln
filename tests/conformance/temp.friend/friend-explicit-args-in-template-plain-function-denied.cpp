// [temp.friend]/1.1 (WP-5992): in a class template, the friend
// `int N::f<int>(int &);` is the specialization, never the non-template
// function `N::f(int &)` of the same type: that one gets no access.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 18:28 error "'x' is a private member of 'S<char>'"
//@ diag: 14:7 note "implicitly declared private here"
namespace N {
template <class T> int f(T &);
int f(int &);
} // namespace N
template <class U> class S {
  int x = 3;
  friend int N::f<int>(int &);
};
S<char> s;
int N::f(int &) { return s.x; }
