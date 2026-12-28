// [basic.lookup.qual.general]/2-3, [over.ref]/1: `c->N::B::m()` on an object `c` of
// class type that has an `operator->`. When `c` itself is of the current
// instantiation (the class's own name, or `C<T>`, `C<T *>`, `C<T, int, Ts...>`
// written out, in the class, a member of it or a friend defined in it), the `N`
// that the definition found stands, whatever the `operator->` returns. clang 19 and
// 22 and g++ 13, 14 and 16.1 agree: 1. When `c` is of another class (another
// specialization, a member or local class that does not enclose the access), `N` is
// looked up again in the class the last `operator->` returns, as clang does: 2;
// g++ gives 1 there (WP-5792).
//@ expect: run
//@ std: c++20
//@ stdout: reviewed: 1 1 1
//@ stdout: own class: self 1, base 1, chain 1, value 1, *this 1, nested 1, lambda 1, own N 1
//@ stdout: own forms: overload 1, template 1, decltype 1, destructor 1
//@ stdout: written: primary 1, partial 1, default argument 1, pack 1, value 1, constrained 1, member template 1
//@ stdout: friends: own 1, written 1, partial 1, template 1, lambda 1
//@ stdout: other class: argument 2, partial 2, value 2, member class 2, friend of member class 2, local class 2
extern "C" int printf(const char *, ...);
int gone;
struct B1 {
  int m() { return 1; }
  int o(int) { return 1; }
  int o(char) { return 1; }
  template <class U> int f() { return 1; }
  char r();
  ~B1() { gone = 1; }
};
struct B2 {
  int m() { return 2; }
  int o(int) { return 2; }
  int o(char) { return 2; }
  template <class U> int f() { return 2; }
  long r();
  ~B2() { gone = 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};
template <class T> T &object() {
  alignas(T) static char c[sizeof(T)];
  return reinterpret_cast<T &>(c);
}
template <class P> struct Ptr { P *operator->() { return &object<P>(); } };

namespace reviewed {
template <class T> struct C : T {
  C *operator->() { return this; }
  int f() { C &c = *this; return c->N::B::m(); }
  int g(C *p) { return p->N::B::m(); }
};
template <class T> struct D {
  T t;
  T *operator->() { return &t; }
  int f() { D &d = *this; return d->N::B::m(); }
};
}  // namespace reviewed

template <class T> struct Own : T {
  Own *operator->() { return this; }
  int self(Own &c) { return c->N::B::m(); }
  int value() { Own c; return c->N::B::m(); }
  int star() { return (*this)->N::B::m(); }
  int lambda(Own &c) { return [&](auto) { return c->N::B::m(); }(0); }
  struct In { int nested(Own &c) { return c->N::B::m(); } };
  int overload(Own &c) { return c->N::B::o(1); }
  int templ(Own &c) { return c->N::B::template f<int>(); }
  int type(Own &c) { return sizeof(c->N::B::r()) == 1 ? 1 : 2; }
  int destructor(Own &c) { c->N::B::~B(); return gone; }
  int written(Own<T> &c) { return c->N::B::m(); }
  friend int of_own(Own &c) { return c->N::B::m(); }
  friend int of_written(Own<T> &c) { return c->N::B::m(); }
  template <class U> friend int of_template(Own<T> &c, U) { return c->N::B::m(); }
  friend int of_lambda(Own<T> &c) { return [&](auto) { return c->N::B::m(); }(0); }
  template <class U> int argument(Own<U> &c) { return c->N::B::m(); }
};
template <class T> struct ToBase : T {
  T *operator->() { return this; }
  int f(ToBase &c) { return c->N::B::m(); }
};
template <class T> struct Chain : T {
  Ptr<T> operator->() { return {}; }
  int f(Chain &c) { return c->N::B::m(); }
};
template <class T> struct HasN : T {
  struct N { using B = B1; };
  T *operator->() { return this; }
  int f(HasN &c) { return c->N::B::m(); }
};

template <class T, class U = int> struct Part;
template <class T> struct Part<T *> : T {
  T *operator->() { return this; }
  int f(Part<T *, int> &c) { return c->N::B::m(); }
  int g(Part<T *> &c) { return c->N::B::m(); }
  template <class U> int other(Part<U *> &c) { return c->N::B::m(); }
  friend int of_partial(Part<T *> &c) { return c->N::B::m(); }
};
template <class T, class... Ts> struct Pack;
template <class T, class... Ts> struct Pack<T, int, Ts...> : T {
  T *operator->() { return this; }
  int f(Pack<T, int, Ts...> &c) { return c->N::B::m(); }
};
template <class T, int I> struct Value : T {
  T *operator->() { return this; }
  int other(Value<T, 0> &c) { return c->N::B::m(); }
};
template <class T> struct Value<T, 1> : T {
  T *operator->() { return this; }
  int f(Value<T, 1> &c) { return c->N::B::m(); }
};
template <class T> struct Constrained {};
template <class T> requires (sizeof(T) > 0) struct Constrained<T> : T {
  T *operator->() { return this; }
  int f(Constrained<T> &c) { return c->N::B::m(); }
};
template <class V> struct Outer {
  template <class T> struct In : T {
    T *operator->() { return this; }
    int f(In<T> &c) { return c->N::B::m(); }
  };
};
template <class T> struct Members {
  struct K : T {
    K *operator->() { return this; }
    friend int of_member_class(K &c) { return c->N::B::m(); }
  };
  int f(K &c) { return c->N::B::m(); }
};
template <class T> int local(T) {
  struct L : T { L *operator->() { return this; } } l;
  return l->N::B::m();
}

int main() {
  reviewed::C<X> c;
  reviewed::D<X> d;
  printf("reviewed: %d %d %d\n", c.f(), c.g(&c), d.f());
  Own<X> o;
  ToBase<X> b;
  Chain<X> ch;
  HasN<X> h;
  printf("own class: self %d, base %d, chain %d, value %d, *this %d, nested %d, lambda %d, own N %d\n", o.self(o),
         b.f(b), ch.f(ch), o.value(), o.star(), Own<X>::In{}.nested(o), o.lambda(o), h.f(h));
  printf("own forms: overload %d, template %d, decltype %d, destructor %d\n", o.overload(o), o.templ(o), o.type(o),
         o.destructor(object<Own<X>>()));
  Part<X *> p;
  Pack<X, int, char> pk;
  Value<X, 1> v1;
  Constrained<X> cs;
  Outer<int>::In<X> in;
  printf("written: primary %d, partial %d, default argument %d, pack %d, value %d, constrained %d, member template %d\n",
         o.written(o), p.f(p), p.g(p), pk.f(pk), v1.f(v1), cs.f(cs), in.f(in));
  printf("friends: own %d, written %d, partial %d, template %d, lambda %d\n", of_own(o), of_written(o), of_partial(p),
         of_template(o, 0), of_lambda(o));
  Value<X, 0> v0;
  Members<X>::K k;
  printf("other class: argument %d, partial %d, value %d, member class %d, friend of member class %d, local class %d\n",
         o.argument(o), p.other(p), v0.other(v0), Members<X>{}.f(k), of_member_class(k), local(X{}));
}
