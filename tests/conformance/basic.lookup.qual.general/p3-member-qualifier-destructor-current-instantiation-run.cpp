// [basic.lookup.qual.general]/3, [temp.dep.type]/1: the qualifier of a
// destructor name on an object of the current instantiation is not looked up
// again when the class has a base with another `N`: the definition's `N` stands
// (WP-5792; the k1 form of spec/sema-templates.md). clang 19 and 22 and g++ 13,
// 14 and 16.1 give 1 for each.
// By the letter of [temp.dep.type]/5.4 the name would be dependent in a class with a
// dependent base: docs/status/deviations.md.
//@ expect: run
//@ stdout: primary=11 partial=11 member_template=11 out_of_class=11 lambda=1 friend=1 friend_of_partial=1 friend_of_member_template=1 initializer=1
extern "C" int printf(const char *, ...);
int r;
struct B1 { int a; ~B1() { r = 1; } };
struct B2 { int b; ~B2() { r = 2; } };
namespace N { using B = B1; }
struct X { struct N { using B = B2; }; };
struct D : X {};

template <class T> struct A : T, B1, B2 {
  int f() { r = 0; this->N::B::~B(); return r; }
  int g(A *c) { r = 0; c->N::B::~B(); return r; }
  friend int fr(A *c) { r = 0; c->N::B::~B(); return r; }
};
template <class T, class U> struct P;
template <class T, class U> struct P<T *, U *> : T, B1, B2 {
  int f() { r = 0; this->N::B::~B(); return r; }
  int g(P *c) { r = 0; c->N::B::~B(); return r; }
  int o(P *c);
  int l() {
    return [this](auto) { r = 0; this->N::B::~B(); return r; }(0);
  }
  friend int fr(P *c) { r = 0; c->N::B::~B(); return r; }
};
template <class T, class U> int P<T *, U *>::o(P *c) {
  r = 0;
  this->N::B::~B();
  int a = r;
  r = 0;
  c->N::B::~B();
  return a * 10 + r;
}
template <class T> struct O {
  template <class U> struct M : U, B1, B2 {
    int f() { r = 0; this->N::B::~B(); return r; }
    int g(M *c) { r = 0; c->N::B::~B(); return r; }
    friend int fr(M *c) { r = 0; c->N::B::~B(); return r; }
  };
};
template <class T, class U> struct I;
template <class T, class U> struct I<T *, U *> : T, B1, B2 {
  int i = (r = 0, this->N::B::~B(), r);
};

int main() {
  auto *a = (A<D> *)new char[sizeof(A<D>)];
  auto *p = (P<D *, int *> *)new char[sizeof(P<D *, int *>)];
  auto *m = (O<int>::M<D> *)new char[sizeof(O<int>::M<D>)];
  printf("primary=%d%d partial=%d%d", a->f(), a->g(a), p->f(), p->g(p));
  printf(" member_template=%d%d out_of_class=%d lambda=%d", m->f(), m->g(m), p->o(p), p->l());
  printf(" friend=%d friend_of_partial=%d friend_of_member_template=%d", fr(a), fr(p), fr(m));
  auto *i = new I<D *, int *>();
  printf(" initializer=%d\n", i->i);
}
