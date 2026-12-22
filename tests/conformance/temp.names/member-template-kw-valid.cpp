// [temp.names]/5 (CWG1835): valid uses of `template` after `.` and `->`
// (member function templates, operator templates, qualified templates,
// simple-template-id qualifiers with nested `>>`, non-type `(1>2)`,
// dependent member args, empty `<>`, chained `template`, destructors,
// `decltype`, `requires`, default arguments, dependent and concrete
// objects) stay accepted in C++20 (WP-5530).
//@ expect: compile-ok
//@ std: c++20

template<class> struct Y {};
template<class> struct Z {};

template<class = int> struct X {
  static int k() { return 1; }
  template<class> static int tk() { return 2; }
  template<class> struct Inner { static int k() { return 3; } };
  ~X() {}
};
template<bool Cond> struct NB { static int k() { return Cond ? 4 : 5; } };

namespace old {
template<class> struct OX { static int k() { return 1; } };
}

struct Ops {
  template<class T> int f() { return 1; }
  template<class T> int operator()() { return 2; }
  template<class T> int operator+(int x) { return x; }
  struct Sub { template<class T> static int sf() { return 3; } };
};

struct Env {
  template<class U> struct a { using c = U; };
  template<class> struct b {};

  struct S : X<Y<int>>, NB<(1>2)>, X<a<b<int>>::c>, X<>,
             X<int>::Inner<Z<char>>, old::OX<int>, Ops, Ops::Sub {};

  template<class T> static int v_dep_arg(T* p, T& r) {
    return p->template X<a<b<int>>::c>::k() + r.template X<a<b<int>>::c>::k();
  }
  static int concrete_dep_arg(S* s, S& r) {
    return s->template X<a<b<int>>::c>::k() + r.template X<a<b<int>>::c>::k();
  }
};

template<class T> int v_mem_fn(T* p, T& r) { return p->template f<int>() + r.template f<int>(); }
template<class T> int v_qual_after(T* p, T& r) { return p->Sub::template sf<int>() + r.Sub::template sf<int>(); }
template<class T> int v_rooted(T* p, T& r) { return p->::old::template OX<int>::k() + r.::old::template OX<int>::k(); }
template<class T> int v_op_call(T* p, T& r) { return p->template operator()<int>() + r.template operator()<int>(); }
template<class T> int v_op_plus(T* p, T& r) { return p->template operator+<int>(1) + r.template operator+<int>(1); }
template<class T> int v_vis_nest_gt(T* p, T& r) { return p->template X<Y<int>>::k() + r.template X<Y<int>>::k(); }
template<class T> int v_vis_nontype(T* p, T& r) { return p->template NB<(1>2)>::k() + r.template NB<(1>2)>::k(); }
template<class T> int v_vis_empty(T* p, T& r) { return p->template X<>::k() + r.template X<>::k(); }
template<class T> int v_vis_chain(T* p, T& r) { return p->template X<int>::template Inner<Z<char>>::k() + r.template X<int>::template Inner<Z<char>>::k(); }
template<class T> int v_vis_tk(T* p, T& r) { return p->template X<int>::template tk<int>() + r.template X<int>::template tk<int>(); }
template<class T> void v_vis_dtor(T* p, T& r) { p->template X<int>::~X(); r.template X<int>::~X(); }

template<class T> auto v_decltype(T* p) -> decltype(p->template X<Y<int>>::k()) { return p->template X<Y<int>>::k(); }
template<class T> int v_defarg(T* p, int x = static_cast<T*>(nullptr)->template X<Y<int>>::k()) { return x + p->template X<>::k(); }

template<class T> concept HasValid = requires(T* p, T& r) {
  p->template X<Y<int>>::k();
  r.template X<Y<int>>::k();
  p->template f<int>();
  p->::old::template OX<int>::k();
};
static_assert(HasValid<Env::S>);

int concrete(Env::S* s, Env::S& r, X<int>* ds, X<int>& dr) {
  ds->template X<int>::~X();
  dr.template X<int>::~X();
  return s->template f<int>() + r.template f<int>()
       + s->Sub::template sf<int>() + r.Sub::template sf<int>()
       + s->template operator()<int>() + r.template operator()<int>()
       + s->template operator+<int>(1) + r.template operator+<int>(1)
       + s->template X<Y<int>>::k() + r.template X<Y<int>>::k()
       + s->template NB<(1>2)>::k() + r.template NB<(1>2)>::k()
       + Env::concrete_dep_arg(s, r)
       + s->template X<>::k() + r.template X<>::k()
       + s->template X<int>::template Inner<Z<char>>::k()
       + r.template X<int>::template Inner<Z<char>>::k()
       + s->template X<int>::template tk<int>()
       + s->::old::template OX<int>::k() + r.::old::template OX<int>::k();
}

struct QualBase {
  template<class T> int f() { return 1; }
};
struct QualDer : QualBase {
  int f;
};
int v_qual_hides_non_tmpl(QualDer& d, QualDer* p) {
  return d.QualBase::template f<int>() + p->QualBase::template f<int>();
}

struct MixedOvl {
  int f(int) { return 1; }
  template<class T> int f(T) { return 2; }
};
int v_mixed_ovl(MixedOvl& m, MixedOvl* p) {
  return m.template f<int>(1) + p->template f<int>(1);
}

struct PreFoundBase {
  template<class U> int f() { return 1; }
};
template<class T> struct PreFoundDer : PreFoundBase {
  template<class V> auto g() -> decltype(this->template f<V>()) { return 0; }
  int f;
};
int v_prefound_hidden_later() {
  PreFoundDer<int> d;
  return d.g<int>();
}

int use(Env::S* s, X<int>* ds, QualDer* qd, MixedOvl* mo) {
  v_vis_dtor(ds, *ds);
  return v_mem_fn(s, *s) + v_qual_after(s, *s) + v_rooted(s, *s)
       + v_op_call(s, *s) + v_op_plus(s, *s)
       + v_vis_nest_gt(s, *s) + v_vis_nontype(s, *s) + Env::v_dep_arg(s, *s)
       + v_vis_empty(s, *s) + v_vis_chain(s, *s) + v_vis_tk(s, *s)
       + v_decltype(s) + v_defarg(s) + concrete(s, *s, ds, *ds)
       + v_qual_hides_non_tmpl(*qd, qd) + v_mixed_ovl(*mo, mo)
       + v_prefound_hidden_later();
}
