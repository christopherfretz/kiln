// [temp.dep.type]/1.1, /5, [basic.lookup.qual.general]/2-3: in a class template `C` whose
// parameters are not all types, a data member of `C` itself and a pointer to `C` give an object of
// the current instantiation as in any other class template: `N` in `self->N::B::m()` is the
// definition's (4), and so it is through an array element, a cast, an own static member and in
// the partial specialization `P<T, 0>`. A member class's `h.p` is not known: 50. clang 19 and 22
// agree; g++ 16.1 prints 4 also for `h.p` (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ stdout: int 0 0, pack 0 0, auto 0 0, template 0 0, partial 0 0, value 0
//@ stdout: member class 50 50 50 50 50
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
template <class> struct W {};
#define BODY(C)                                                                                 \
  C *self = this, *arr[1] = {this};                                                             \
  static inline C *stat;                                                                        \
  struct H { C *p; };                                                                           \
  int f(C *q, C &r) {                                                                           \
    stat = this;                                                                                \
    C *l = q, *a[1] = {q};                                                                      \
    int k = 0;                                                                                  \
    k += self->N::B::m() != 4;                                                                  \
    k += this->self->N::B::m() != 4;                                                            \
    k += this->C::self->N::B::m() != 4;                                                         \
    k += (*this).self->N::B::m() != 4;                                                          \
    k += q->self->N::B::m() != 4;                                                               \
    k += r.self->self->N::B::m() != 4;                                                          \
    k += arr[0]->N::B::m() != 4;                                                                \
    k += q->arr[0]->N::B::m() != 4;                                                             \
    k += stat->N::B::m() != 4;                                                                  \
    k += l->self->N::B::m() != 4;                                                               \
    k += a[0]->self->N::B::m() != 4;                                                            \
    k += static_cast<C *>(q)->self->N::B::m() != 4;                                             \
    k += (new C)->self->N::B::m() != 4;                                                         \
    return k;                                                                                   \
  }                                                                                             \
  int g(C *q) {                                                                                 \
    return [&](auto) { return (q->self->N::B::m() != 4) + (this->self->N::B::m() != 4); }(0);   \
  }                                                                                             \
  int h(H h) { return h.p->N::B::m(); }
template <class T, int I> struct Int : T, B1 { BODY(Int) };
template <class T, int... I> struct Pack : T, B1 { BODY(Pack) };
template <class T, auto I> struct Auto : T, B1 { BODY(Auto) };
template <class T, template <class> class U> struct Templ : T, B1 { BODY(Templ) };
template <class T, int I> struct P;
template <class T> struct P<T, 0> : T, B1 { BODY(P) };
template <int> struct Y : B2 { struct N { using B = B2; }; };
template <int I> struct Value : Y<I>, B1 {
  int f(Value *p, Value &r) {
    return (((Value<I> *)p)->N::B::m() != 4) + (static_cast<Value<I> &>(r).N::B::m() != 4) +
           (Value<I>().N::B::m() != 4);
  }
};
int main() {
  static Value<1> v;
  static Int<X, 1> i;
  static Pack<X, 1, 2> p;
  static Auto<X, 1> a;
  static Templ<X, W> t;
  static P<X, 0> s;
  printf("int %d %d, pack %d %d, auto %d %d, template %d %d, partial %d %d, value %d\n", i.f(&i, i),
         i.g(&i), p.f(&p, p), p.g(&p), a.f(&a, a), a.g(&a), t.f(&t, t), t.g(&t), s.f(&s, s),
         s.g(&s), v.f(&v, v));
  printf("member class %d %d %d %d %d\n", i.h({&i}), p.h({&p}), a.h({&a}), t.h({&t}),
         s.h({&s}));
}
