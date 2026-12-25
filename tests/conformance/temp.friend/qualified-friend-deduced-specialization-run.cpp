// [temp.friend]/1.2, [temp.deduct.decl]: a qualified friend function
// declaration that matches no non-template function names the
// specialization of a function template that its declared type deduces, for
// a namespace qualifier as for a class (WP-5992; WP-4031). Kiln rejected
// these ("friend declaration of 'f' does not match any declaration in
// namespace 'acme'"). Every function reads a private member through the
// friend: `::acme::f`, `acme::f`, the global `::f`, a namespace alias,
// operators, an inline namespace, a template first declared by a friend
// declaration, a deduced return type, defaulted and pack parameters,
// partial ordering whichever template is declared first, a non-template
// function that wins, and an explicit specialization declared before or
// after the class, and a parameter type that is not the class (`N::u(char)`,
// WP-4031). The denied sibling shows what is not befriended.
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5
//@ stdout: 6 7 8
//@ stdout: 9 10 11 12
//@ stdout: 13 14
//@ stdout: 15 16
//@ stdout: 17 18
//@ stdout: 19
extern "C" int printf(const char *, ...);
class S;
namespace acme {
template <class T> int f(T &t) { return t.m; }
template <class T> int g(T &t) { return t.m + 1; }
template <class T> bool operator==(const T &a, const T &b) { return a.m == b.m; }
template <class T> int operator<<(int n, const T &t) { return n + t.m; }
inline namespace v1 {
template <class T> int in(T &t) { return t.m + 7; }
}
struct H {
  template <class T> friend int hidden(T &);
};
template <class T> int hidden(T &t) { return t.m + 8; }
template <class T> auto ret_auto(T &t) { return t.m + 9; }
template <class R, class T> R ret_deduced(T &t) { return t.m + 10; }
template <class T, class U = int, class... P> int pack(T &t, P...) { return t.m + 11; }
// The more specialized template is declared last, then first.
template <class T> int order(T) { return -1; }
template <class T> int order(T *t) { return t->m + 12; }
template <class T> int order2(T *t) { return t->m + 13; }
template <class T> int order2(T) { return -1; }
// A non-template function wins, declared before or after the template.
int plain(S &);
template <class T> int plain(T &) { return -1; }
template <class T> int plain2(T &) { return -1; }
int plain2(S &);
// Explicit specializations.
template <class T> int before(T &) { return -1; }
template <> int before(S &);
template <class T> int after(T &) { return -1; }
} // namespace acme
template <class T> int global(T &t) { return t.m + 2; }
namespace alias = acme;
namespace N {
template <class U> int u(U);
}

class S {
  friend int ::acme::f(S &);
  friend int acme::g(S &);
  friend int ::global(S &);
  friend bool acme::operator==(const S &, const S &);
  friend int(::acme::operator<<)(int, const S &);
  friend int alias::in(S &);
  friend int ::acme::hidden(S &);
  friend auto ::acme::ret_auto(S &);
  friend int ::acme::ret_deduced(S &);
  friend int ::acme::pack(S &, int, long);
  friend int ::acme::order(S *);
  friend int ::acme::order2(S *);
  friend int ::acme::plain(S &);
  friend int ::acme::plain2(S &);
  friend int ::acme::before(S &);
  friend int ::acme::after(S &);
  friend int N::u(char);
  int m = 1;
  static const int n = 19;
};
int acme::plain(S &s) { return s.m + 14; }
int acme::plain2(S &s) { return s.m + 15; }
template <> int acme::before(S &s) { return s.m + 16; }
template <> int acme::after(S &s) { return s.m + 17; }
template <class U> int N::u(U) { return S::n; }

int main() {
  S s;
  printf("%d %d %d %d %d\n", acme::f(s), acme::g(s), ::global(s), acme::operator==(s, s) + 3,
         acme::operator<<(4, s));
  printf("%d %d %d\n", acme::operator<<(5, s), acme::in(s) - 1, acme::hidden(s) - 1);
  printf("%d %d %d %d\n", acme::ret_auto(s) - 1, acme::ret_deduced<int>(s) - 1,
         acme::pack(s, 0, 0L) - 1, acme::order(&s) - 1);
  printf("%d %d\n", acme::order(&s), acme::order2(&s));
  printf("%d %d\n", acme::plain(s), acme::plain2(s));
  printf("%d %d\n", acme::before(s), acme::after(s));
  printf("%d\n", N::u('c'));
}
