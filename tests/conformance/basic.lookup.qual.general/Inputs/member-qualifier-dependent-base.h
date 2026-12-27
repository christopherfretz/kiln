// The templates of p3-member-qualifier-dependent-base-pch-run.cpp.
struct B2 { int d = 50; int m() { return 50; } template <int I> int t() { return I; } };
int A;
template <class T> struct C : T {
  int f() { return this->A::m(); }
  int g(C *p) { return p->M::Q::m(); }
  int data() { return [this](auto a) { return this->A::d + a; }(0); }
  int id() { return this->A::template t<50>(); }
  C *operator->() { return this; }
  int arrow(C &c) { return c->A::m(); }
  int dmi = this->A::m();
};
template <class T> struct P;
template <class T> struct P<T *> : T { int f() { return this->A::m(); } };
template <class T> int object(T &t) { return t.A::m(); }
