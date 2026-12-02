// [temp.expl.spec]/2 (CWG727), [temp.expl.spec]/17 (WP-3861): a class-scope
// explicit specialization of a constructor template of a class template is
// a specialization of the member template in each instantiation, so
// `template<> template<> W<int>::W(short)` (one header for `W<int>`, one
// for the constructor template) redefines it there; also one only the
// instantiation matches (`Q(T)` of `Q(U *)`). Each stays explicit.
//@ expect: run
//@ std: c++20
//@ stdout: 3 4 1
extern "C" int printf(const char *, ...);
template <class T> struct W {
  int v;
  template <class U> explicit W(U) : v(1) {}
  template <> W(short);
};
template <> template <> W<int>::W(short) : v(3) {}
template <class T> struct Q {
  int v;
  template <class U> explicit Q(U *) : v(1) {}
  template <> Q(T);
};
template <> template <> Q<int *>::Q(int *) : v(4) {}
static_assert(!__is_convertible(short, W<int>));
static_assert(!__is_convertible(int *, Q<int *>));
int main() {
  W<int> a((short)1);
  Q<int *> b((int *)0);
  Q<int *> c((char *)0);
  printf("%d %d %d\n", a.v, b.v, c.v);
}
