// [temp.expl.spec]/2 (CWG727), [temp.expl.spec]/7 (WP-3861): the
// definition of a class-scope explicit specialization of a constructor or
// `operator=` template of a class template is the one written in the class,
// instantiated with each specialization of the class; the call picks it
// over the template (also one only an instantiation matches, `Q(T)` of
// `Q(U *)`).
//@ expect: run
//@ std: c++20
//@ stdout: 2 3 9 6 7 2
//@ stdout: 2 1
extern "C" int printf(const char *, ...);
int assigned;
template <class T> struct W {
  int v;
  template <class U> explicit(sizeof(U) > sizeof(T)) W(U) : v(1) {}
  template <> W(long) : v(2) {}
  template <> W(char) : v(3) {}
  template <class U> W(U, T) : v(4) {}
  template <> W(int, T) : v(5 + sizeof(T)) {}
  template <class U> W &operator=(U) {
    assigned = 6;
    return *this;
  }
  template <> W &operator=(short) {
    assigned = 7;
    return *this;
  }
};
template <class T> struct Q {
  int v;
  template <class U> explicit Q(U *) : v(1) {}
  template <> Q(T) : v(2) {}
};
int main() {
  W<int> a(1L);
  W<int> b = 'c';
  W<int> c(1, 2);
  W<char> d(1, 'x');
  d = 1.0;
  int da = assigned;
  W<int> e(1L);
  e = (short)1;
  int ea = assigned;
  W<long> h = 1L;
  printf("%d %d %d %d %d %d\n", a.v, b.v, c.v, da, ea, h.v);
  Q<int *> q((int *)nullptr);
  Q<int *> r((char *)nullptr);
  printf("%d %d\n", q.v, r.v);
}
