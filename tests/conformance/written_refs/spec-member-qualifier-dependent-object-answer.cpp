// The answer of a definition-only record (spec/ast.md §18.16.9) on a member qualifier in a
// class without a dependent base (WP-6021). `local`: the object is of the class `C` itself
// and is reached through data members of local classes, which nothing can specialize:
// `dependent-object,base=no`. `member`: at least one member on the way is of a member
// class, which an explicit specialization can replace: `base=no`, which does not speak
// about explicit specializations (`H::in` too). `unknown`: the object's type depends on a
// template parameter, or an operator gives it, or a member found in a base of a class with
// a dependent base, which a member of the dependent base can hide: `dependent-
// object,base=unknown`, never `base=no`.
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ std: c++20
//@ written-refs: spec-member-qualifier-dependent-object-answer.refs
namespace legacy { struct B { int m(); }; }
template <class T> T &&declval();
template <class T> struct C : legacy::B {
  typedef C Self;
  struct H : legacy::B { C *p; T t; T *tp; C<T *> *other; H *hp; C *f(); T g(); auto d(); C &r; Self *s; C<T> *w; static C *st; union { C *u; }; struct K { H *h; }; int in(K k); };
  struct Dep : T { C *p; };
  struct K { C *p; };
  struct V : T, virtual K { };
  struct VV : V { };
  struct W : V { using K::p; };
  struct Y { decltype(((V *)0)->p) q; typename V::Q z; };
  template <class U> struct HT { C *p; U *u; };
  struct A { C a[2]; C *b[2]; };
  typename C<T *>::H *oh();
  int local() {
    struct L { C *p; L *lp; C &r; Self *s; C<T> *w; C a[2]; C *b[2]; union { C *u; }; struct F { C *p; } f; };
    L *l;
    struct Dep : T { C *p; } e;
    l->p->legacy::B::m();
    l->lp->p->legacy::B::m();
    l->r.legacy::B::m();
    l->s->legacy::B::m();
    l->w->legacy::B::m();
    l->a->legacy::B::m();
    l->a[1].legacy::B::m();
    l->b[1]->legacy::B::m();
    l->u->legacy::B::m();
    l->f.p->legacy::B::m();
    (*l->p).legacy::B::m();
    l->p[0].legacy::B::m();
    e.p->legacy::B::m();
    return 0;
  }
  int member(H h, Dep e, A k) {
    struct L { C *p; H *h; } l;
    h.p->legacy::B::m();
    h.hp->p->legacy::B::m();
    h.r.legacy::B::m();
    h.s->legacy::B::m();
    h.w->legacy::B::m();
    h.st->legacy::B::m();
    h.u->legacy::B::m();
    e.p->legacy::B::m();
    l.h->p->legacy::B::m();
    (*h.p).legacy::B::m();
    h.p[0].legacy::B::m();
    k.a->legacy::B::m();
    k.a[1].legacy::B::m();
    k.b[1]->legacy::B::m();
    return 0;
  }
  template <class U> int unknown(T t, T *tp, H h, U u, C c, C *p, C *a[], T C::*tm, typename C<T *>::H oh, C<U> *cu, typename T::X x, V v2, VV vv, W w2, Y y, HT<int> hi, HT<U> hu, A k) {
    struct LV : T, virtual K { } lv;
    struct L { C *p; T *t; L *l; } l;
    l.t->legacy::B::m();
    (*&l.p)->legacy::B::m();
    (l.p + 1)->legacy::B::m();
    l.l->l->t->legacy::B::m();
    v2.p->legacy::B::m();
    vv.p->legacy::B::m();
    w2.p->legacy::B::m();
    lv.p->legacy::B::m();
    y.q->legacy::B::m();
    y.z->legacy::B::m();
    hi.p->legacy::B::m();
    hi.u->legacy::B::m();
    hu.p->legacy::B::m();
    k.a[t].legacy::B::m();
    k.b[h.p - p]->legacy::B::m();
    (*&p)->legacy::B::m();
    (*&h.p)->legacy::B::m();
    (h.p + 1)->legacy::B::m();
    (0, p)->legacy::B::m();
    (p ? p : h.p)->legacy::B::m();
    (p = h.p)->legacy::B::m();
    a[h.p - p]->legacy::B::m();
    t.legacy::B::m();
    tp->legacy::B::m();
    h.t.legacy::B::m();
    h.tp->legacy::B::m();
    h.other->legacy::B::m();
    h.t.p->legacy::B::m();
    declval<T>().legacy::B::m();
    declval<T>()->legacy::B::m();
    x.legacy::B::m();
    x.p->legacy::B::m();
    oh.p->legacy::B::m();
    this->oh()->p->legacy::B::m();
    h.f()->legacy::B::m();
    h.g().legacy::B::m();
    h.d().legacy::B::m();
    auto v = h.p;
    v->legacy::B::m();
    auto &w = *h.p;
    w.legacy::B::m();
    decltype(h.p) z = h.p;
    z->legacy::B::m();
    cu->legacy::B::m();
    cu->self()->legacy::B::m();
    (this->*tm).legacy::B::m();
    (t, p)->legacy::B::m();
    (p + t)->legacy::B::m();
    (p ? p : t)->legacy::B::m();
    (t = p)->legacy::B::m();
    a[t]->legacy::B::m();
    a[u]->legacy::B::m();
    a[h.t]->legacy::B::m();
    (&c)->legacy::B::m();
    (&*h.p)->legacy::B::m();
    (c, p)->legacy::B::m();
    (h, p)->legacy::B::m();
    (p, c).legacy::B::m();
    (c = c).legacy::B::m();
    (c + 1)->legacy::B::m();
    (*c).legacy::B::m();
    (++c).legacy::B::m();
    c[0].legacy::B::m();
    ({ t; }).legacy::B::m();
    static_cast<T *>(h.p)->legacy::B::m();
    [&](auto g) { return g->legacy::B::m(); }(p);
    [&](auto g) { return g.p->legacy::B::m(); }(h);
    return 0;
  }
  C *self();
};
template <class T> int C<T>::H::in(K k) { return k.h->legacy::B::m(); }
