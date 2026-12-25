// [temp.friend]/1.2, [dcl.constexpr]/1 (WP-5992, WP-5928): a qualified
// friend that names a specialization of a function template by deduction,
// or with a template argument list, and that differs from the template in
// `constexpr` or `consteval`: accepted, it changes nothing of the
// specialization and gives it access, in a class and in a class template.
// g++ 13 and 14 reject the friends of the class that is no template.
//@ skip(clang): clang 19/22 take the consteval of the friend, so the specialization is immediate
//@ expect: run
//@ std: c++20
//@ stdout: 1 1 1 1 1 1
//@ stdout: 1 1 1 1 1 1
extern "C" int printf(const char *, ...);
namespace acme {
template <class T> constexpr int is(T &t) { return t.m; }
template <class T> constexpr int is2(T &t) { return t.m; }
template <class T> int adds(T &t) { return t.m; }
template <class T> int adds2(T &t) { return t.m; }
template <class T> int immediate(T &t) { return t.m; }
template <class T> int immediate2(T &t) { return t.m; }
} // namespace acme
class S {
  friend int ::acme::is(S &);
  friend int ::acme::is2<>(S &);
  friend constexpr int ::acme::adds(S &);
  friend constexpr int ::acme::adds2<>(S &);
  friend consteval int ::acme::immediate(S &);
  friend consteval int ::acme::immediate2<>(S &);
  int m = 1;
};
template <class U> class D {
  friend int ::acme::is(D &);
  friend int ::acme::is2<>(D &);
  friend constexpr int ::acme::adds(D &);
  friend constexpr int ::acme::adds2<>(D &);
  friend consteval int ::acme::immediate(D &);
  friend consteval int ::acme::immediate2<>(D &);
  int m = 1;
};
template <class T> void show(T &t) {
  printf("%d %d %d %d %d %d\n", acme::is(t), acme::is2(t), acme::adds(t), acme::adds2(t),
         acme::immediate(t), acme::immediate2(t));
}
int main() {
  S s;
  D<int> d;
  show(s);
  show(d);
}
