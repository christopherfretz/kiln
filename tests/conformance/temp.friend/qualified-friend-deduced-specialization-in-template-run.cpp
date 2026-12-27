// [temp.friend]/1.2 in a class template (WP-4031, WP-5992): a qualified
// friend whose type depends on the class's parameters is matched for each
// specialization of the class, and one whose type does not is matched at
// the definition as well. Kiln rejected the class template's definition or
// each of its instantiations. Every function reads a private member through
// the friend. A function declared between the class template and its
// instantiation takes part in the match of the instantiation. A member
// template's specialization named by a friend whose type does not depend on
// the class (`friend int C::k(A &);`) was accepted, but was denied access.
// g++ accepts the friends but denies them access; g++ 13 grants C::k its own.
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4
//@ stdout: 5 6 7
//@ stdout: 8 9
//@ stdout: 10 11 12
//@ stdout: 13
extern "C" int printf(const char *, ...);
struct A {};
template <class U> class S;
namespace acme {
template <class T> int f(T &t) { return t.m; }
template <class T> bool operator==(const T &a, const T &b) { return a.m == b.m; }
inline namespace v1 {
template <class T> int in(T &t) { return t.m + 3; }
}
template <class T> int nondep(T &);
template <class T> int order(T) { return -1; }
template <class T> int order(T *t) { return t->m + 5; }
template <class T> int order2(T *t) { return t->m + 6; }
template <class T> int order2(T) { return -1; }
template <class T> int plain_later(T &) { return -1; }
template <class T> int better_later(T) { return -1; }
int plain(S<int> &);
template <class T> int plain(T &) { return -1; }
} // namespace acme
struct C {
  template <class T> int k(T &);
};
namespace N {
template <class U> int u(U);
}
template <class U> class S {
  friend int ::acme::f(S &);
  friend bool acme::operator==(const S &, const S &);
  friend int ::acme::in(S<U> &);
  friend int ::acme::nondep(A &);
  friend int ::acme::order(S *);
  friend int ::acme::order2(S *);
  friend int ::acme::plain_later(S &);
  friend int ::acme::better_later(S *);
  friend int ::acme::plain(S &);
  friend int C::k(A &);
  friend int N::u(char);
  int m = 1;
  static const int n = 1;
};
template <class U> struct Outer {
  class In {
    friend int ::acme::f(In &);
    int m = 12;
  };
};
namespace acme {
template <class T> int better_later(T *t) { return t->m + 8; }
int plain_later(S<int> &s) { return s.m + 7; }
int plain(S<int> &s) { return s.m + 9; }
template <class T> int nondep(T &) { return S<int>::n + 4; }
} // namespace acme
template <class U> int N::u(U) { return S<int>::n + 12; }
template <class T> int C::k(T &) { return S<int>::n + 10; }

int main() {
  S<int> s;
  S<long> l;
  A a;
  Outer<int>::In in;
  printf("%d %d %d %d\n", acme::f(s), acme::f(l) + 1, acme::operator==(l, l) + 2, acme::in(l));
  printf("%d %d %d\n", acme::nondep(a), acme::order(&s), acme::order2(&s));
  printf("%d %d\n", acme::plain_later(s), acme::better_later(&s));
  printf("%d %d %d\n", acme::plain(s), C().k(a), acme::f(in));
  printf("%d\n", N::u('c'));
}
