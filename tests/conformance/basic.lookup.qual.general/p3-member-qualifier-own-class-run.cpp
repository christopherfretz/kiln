// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1: the object of `x.N::B::m()` is
// of the current instantiation when its class is written as the class's own name or
// as the template with its own arguments (`C<T>`; `C<T *>` in the partial
// specialization `C<T *>`), in a member, a nested class or a friend defined in the
// class. The `N` that the definition found stands then, also with a dependent base:
// clang 19 and 22 and g++ 13, 14 and 16.1 agree on 1. With any other
// arguments the object is of an unknown specialization, although the instantiation
// can make it the same class, and `N` is looked up again, as in clang: 2; g++ gives 1
// there, and rejects `this->N::B::template f<int>()` (WP-5792).
// By the letter of [temp.dep.type]/5.4 the name would be dependent in a class with a
// dependent base: docs/status/deviations.md.
//@ expect: run
//@ std: c++20
//@ stdout: reviewed: 1 1 1 1
//@ stdout: partial: this 1, *this 1, pointer 1, written 1, alias 1, outside 1, nested 1
//@ stdout: member template: this 1, pointer 1, written 1, partial 1
//@ stdout: arguments: pack 1, value 1, constrained 1, template 1, default 1 1 1, pack destructor 1, primary 1 1 1 1
//@ stdout: forms: overload 1, template 1, destructor 1, data 1
//@ stdout: friends: own 1, written 1, partial 1, template 1, lambda 1, of nested 1, known base 1
//@ stdout: other: parameter 2 2, swapped 2, one twice 2, value 2, dependent name 2, primary 2, outer parameter 2, friend 2, omitted 2, no pack 2 2
extern "C" int printf(const char *, ...);
int gone;
struct B1 {
  int d = 1;
  int m() { return 1; }
  int o(int) { return 1; }
  int o(char) { return 1; }
  template <class U> int f() { return 1; }
  ~B1() { gone = 1; }
};
struct B2 {
  int d = 2;
  int m() { return 2; }
  int o(int) { return 2; }
  int o(char) { return 2; }
  template <class U> int f() { return 2; }
  ~B2() { gone = 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN { using value = X; };
void *operator new(decltype(sizeof 0), char *p) noexcept { return p; }
template <class T> T &object() {
  alignas(T) static char c[sizeof(T)];
  return *new (c) T;
}

namespace reviewed {
template <class T> struct P;
template <class T> struct P<T *> : T { int f() { return this->N::B::m(); } };
template <class T> struct O { template <class U> struct Q : U { int f() { return this->N::B::m(); } }; };
template <class T> struct C : T {
  int f() { return this->N::B::m(); }
  friend int ff(C *c) { return c->N::B::m(); }
};
}  // namespace reviewed

template <class T> struct Part;
template <class U> using Alias = Part<U *>;
template <class T> struct Part<T *> : T {
  int self() { return this->N::B::m(); }
  int star() { return (*this).N::B::m(); }
  int pointer(Part *c) { return c->N::B::m(); }
  int written(Part<T *> *c) { return c->N::B::m(); }
  int alias(Alias<T> &c) { return c.N::B::m(); }
  int outside(Part *);
  struct In { int nested(Part<T *> &c) { return c.N::B::m(); } };
  int overload() { return this->N::B::o(1); }
  int templ() { return this->N::B::template f<int>(); }
  int destructor(Part<T *> &c) { c.N::B::~B(); return gone; }
  int data() { return this->N::B::d; }
  friend int of_partial(Part *c) { return c->N::B::m(); }
  template <class U> int parameter(Part<U *> &c) { return c.N::B::m(); }
  template <class U> int primary(Part<U> *c) { return c->N::B::m(); }
};
template <class Q> int Part<Q *>::outside(Part<Q *> *c) { return c->N::B::m(); }

template <class V> struct Outer {
  template <class T> struct In : T {
    int self() { return this->N::B::m(); }
    int pointer(In *c) { return c->N::B::m(); }
    int written(In<T> &c) { return c.N::B::m(); }
    int outer_parameter(In<V> &c) { return c.N::B::m(); }
  };
  template <class T> struct In<T *> : T {
    int written(In<T *> &c) { return c.N::B::m(); }
  };
};

template <class> struct Z;
template <class T, class... Ts> struct Pack;
template <class T, class... Ts> struct Pack<T, int, Ts...> : T {
  int f(Pack<T, int, Ts...> &c) { return c.N::B::m(); }
  int d(Pack<T, int, Ts...> &c) { c.N::B::~B(); return gone; }
  int other(Pack<T, int> &c) { return c.N::B::m(); }
};
template <class T, int I> struct Value;
template <class T, int I> struct Value<T *, I> : T {
  int f(Value<T *, I> &c) { return c.N::B::m(); }
  int other(Value<T *, I + 0> &c) { return c.N::B::m(); }
};
template <class T, int I, template <class> class TT, int... Is> struct Primary : T {
  typedef Primary<T, I, TT, Is...> Self;
  int f(Primary<T, I, TT, Is...> &c) { return c.N::B::m(); }
  int g(Self &c) { return c.N::B::m(); }
  int pointer(Primary<T, I, TT, Is...> *c) { return c->N::B::m(); }
  int array() { Primary<T, I, TT, Is...> c[2]; return c[0].N::B::m(); }
  int other(Primary<T, I, TT> &c) { return c.N::B::m(); }
};
template <class T> struct Constrained {};
template <class T> requires (sizeof(T) > 0) struct Constrained<T> : T {
  int f(Constrained<T> &c) { return c.N::B::m(); }
};
template <template <class> class TT, class T> struct Templ;
template <template <class> class TT, class T> struct Templ<TT, T *> : T {
  int f(Templ<TT, T *> &c) { return c.N::B::m(); }
};
template <class T, class U = int> struct Default;
template <class T> struct Default<T *> : T {
  int f(Default<T *> &c) { return c.N::B::m(); }
};
template <class T, class U = T> struct SameDefault;
template <class T> struct SameDefault<T *, T *> : T {
  int f(SameDefault<T *> &c) { return c.N::B::m(); }
};
template <class T, class U = Z<T>> struct MadeDefault;
template <class T> struct MadeDefault<T *, Z<T *>> : T {
  int f(MadeDefault<T *> &c) { return c.N::B::m(); }
};
template <class T, class U = int> struct OtherDefault;
template <class T, class U> struct OtherDefault<T *, U> : T {
  int omitted(OtherDefault<T *> &c) { return c.N::B::m(); }
};
template <class T, class U> struct Two;
template <class T, class U> struct Two<T *, U *> : T {
  int swapped(Two<U *, T *> &c) { return c.N::B::m(); }
  int twice(Two<T *, T *> &c) { return c.N::B::m(); }
};

template <class T> struct Own : T {
  friend int of_own(Own &c) { return c.N::B::m(); }
  friend int of_written(Own<T> *c) { return c->N::B::m(); }
  template <class U> friend int of_template(Own<T> *c, U) { return c->N::B::m(); }
  template <class U> friend int of_other(Own<U> *c, T) { return c->N::B::m(); }
  friend int of_lambda(Own *c) { return [=](auto) { return c->N::B::m(); }(0); }
  struct In { friend int of_nested(Own<T> *c, In) { return c->N::B::m(); } };
  int name(Own<typename T::value> &c) { return c.N::B::m(); }
  template <class U> int parameter(Own<U> &c) { return c.N::B::m(); }
};

// `B2`, which the `N` of `HN` names, is no base of `KnownBase<HN>`.
template <class T> struct KnownBase : B1, T {
  friend int of_known(KnownBase<T> *c) { return c->N::B::m(); }
};

int main() {
  reviewed::P<X *> rp;
  reviewed::O<int>::Q<X> rq;
  reviewed::C<X> rc;
  printf("reviewed: %d %d %d %d\n", rp.f(), rq.f(), rc.f(), ff(&rc));
  Part<X *> p;
  printf("partial: this %d, *this %d, pointer %d, written %d, alias %d, outside %d, nested %d\n", p.self(), p.star(),
         p.pointer(&p), p.written(&p), p.alias(p), p.outside(&p), Part<X *>::In{}.nested(p));
  Outer<int>::In<X> in;
  Outer<int>::In<X *> inp;
  printf("member template: this %d, pointer %d, written %d, partial %d\n", in.self(), in.pointer(&in), in.written(in),
         inp.written(inp));
  Pack<X, int, char> pk;
  Value<X *, 3> v;
  Primary<X, 3, Z> pr;
  Pack<X, int> none;
  Constrained<X> cs;
  Templ<Z, X *> tt;
  Default<X *> df;
  SameDefault<X *> sd;
  MadeDefault<X *> md;
  OtherDefault<X *> od;
  printf("arguments: pack %d, value %d, constrained %d, template %d, default %d %d %d, pack destructor %d, primary %d %d %d %d\n", pk.f(pk),
         v.f(v), cs.f(cs), tt.f(tt), df.f(df), sd.f(sd), md.f(md), pk.d(object<Pack<X, int, char>>()), pr.f(pr), pr.g(pr), pr.pointer(&pr), pr.array());
  printf("forms: overload %d, template %d, destructor %d, data %d\n", p.overload(), p.templ(),
         p.destructor(object<Part<X *>>()), p.data());
  Own<X> o;
  KnownBase<HN> kb;
  printf("friends: own %d, written %d, partial %d, template %d, lambda %d, of nested %d, known base %d\n", of_own(o), of_written(&o),
         of_partial(&p), of_template(&o, 0), of_lambda(&o), of_nested(&o, Own<X>::In{}),
         of_known(&kb));
  Two<X *, X *> two;
  Outer<X>::In<X> xx;
  printf("other: parameter %d %d, swapped %d, one twice %d, value %d, dependent name %d, primary %d, outer parameter %d, friend %d, omitted %d, no pack %d %d\n",
         o.parameter(o), p.parameter(p), two.swapped(two), two.twice(two), v.other(v), o.name(o), p.primary(&p),
         xx.outer_parameter(xx), of_other(&o, X{}), od.omitted(od), none.other(none), pr.other(pr));
}
