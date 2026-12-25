// The answer of a definition-only record (spec/ast.md §18.16.9) on a member qualifier whose
// object has an operand that is not known at the definition, in a class without a dependent
// base (WP-6021). Every row of `unknown` is `dependent-object,base=unknown`, never a proven
// route: an explicit specialization of `H` can give `h.z` a class with an `operator[]`, `h.p`
// another class, and a member of `T` can hide `p` of `E`. `local` has the rows that are
// `base=no`: the object is reached through data members of local classes only, also from a
// member function of the member class `H` that encloses the access, and `0[l.a]` is `l.a[0]`.
// `settled` has plain routes: an operand that is not known gives neither the value nor the
// type of the object, and nothing can hide a member of a base. An array of `int` has `int`
// elements and a pointer can be tested whatever `h.z` is: `*b`, `!q`, not `b[0]` nor `*q`.
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ std: c++20
//@ written-refs: spec-member-qualifier-unsettled-operand.refs
namespace legacy { struct B { int m(); }; }
int f(int);
struct Base { int n; };
template <class> using Int = int;
template <class U> using Id = U;
template <template <class> class F, class U> using Apply = F<U>;
template <class T> struct C : legacy::B, Base {
  C *self;
  struct H {
    C *p;
    int z;
    int in() {
      struct L { H *h; } l;
      return l.h->p->legacy::B::m();
    }
    int unknown(C **a) { return a[unknown(a)]->legacy::B::m(); }
  };
  int local() {
    struct L { C *a[1]; } l;
    return 0[l.a]->legacy::B::m();
  }
  int unknown(H h, C **a, C *p, T t) {
    struct M { C *a[1]; } m;
    m.a[t]->legacy::B::m();
    int r[__array_rank(__typeof__(h.z)) + 1];
    a[r[0]]->legacy::B::m();
    h.z[a]->legacy::B::m();
    struct K { C *p; };
    struct E : T, K {} e;
    e.p->legacy::B::m();
    struct L : C { int f() { return this->self->legacy::B::m(); } } l;
    l.self->legacy::B::m();
    __builtin_choose_expr(1, h.p, 0)->legacy::B::m();
    __builtin_choose_expr(sizeof(h.z) == 4, p, p)->legacy::B::m();
    _Generic(0, int: h.p)->legacy::B::m();
    _Generic(h.z, default: p)->legacy::B::m();
    (h.p ?: p)->legacy::B::m();
    a[f(h.z)]->legacy::B::m();
    a[h.z ? 0 : 0]->legacy::B::m();
    a[h.z += 0]->legacy::B::m();
    a[__builtin_expect(h.z, 0)]->legacy::B::m();
    a[*new auto(h.z)]->legacy::B::m();
    auto i = h.z;
    a[i]->legacy::B::m();
    typedef __typeof__(h.z) I;
    I()[a]->legacy::B::m();
    Apply<Id, __typeof__(h.z)> v{};
    v[a]->legacy::B::m();
    _Generic(0, int: p, __typeof__(h.p): p)->legacy::B::m();
    a[((int[]){h.z})[0]]->legacy::B::m();
    struct S { static int f() { return 0; } };
    a[S::f()]->legacy::B::m();
    int k[noexcept(h.z)];
    a[k[0]]->legacy::B::m();
    int b[sizeof(h.z)] = {};
    a[b[0]]->legacy::B::m();
    __typeof__(h.z) *q = b;
    a[*q]->legacy::B::m();
    return 0;
  }
  int settled(H h, C **a, C *p) {
    a[sizeof(h.z)]->legacy::B::m();
    a[this->n]->legacy::B::m();
    a[(int)h.z]->legacy::B::m();
    static_cast<C *>(h.p)->legacy::B::m();
    _Generic(0, int: p, default: h.p)->legacy::B::m();
    int k[noexcept(sizeof(h.z))];
    a[k[0]]->legacy::B::m();
    Int<__typeof__(h.z)> i = 0;
    a[i]->legacy::B::m();
    Apply<Int, __typeof__(h.z)> v = 0;
    v[a]->legacy::B::m();
    int b[sizeof(h.z)] = {};
    a[*b]->legacy::B::m();
    a[!b]->legacy::B::m();
    __typeof__(h.z) *q = b;
    a[!q]->legacy::B::m();
    return 0;
  }
};
// The canonical type of `V` is a `V<I>`: `self` is still a `V`, the current instantiation,
// also in a friend defined in it.
template <int I> struct V : legacy::B {
  V *self, *a[1];
  int settled(V *p) {
    self->legacy::B::m();
    p->self->legacy::B::m();
    return a[0]->legacy::B::m();
  }
  friend int of_friend(V *p) { return p->self->legacy::B::m(); }
};
