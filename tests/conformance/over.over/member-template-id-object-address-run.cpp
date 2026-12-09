// [over.over]/1, /3, [expr.unary.op]/4: taking the address of a static member
// function template-id through an object (`&s.sf<int>`, `&sp->sf<int>`,
// `&s.S::sf<int>`, `&(s.sf<int>)`, `&s.mix2<int>`) keeps the member overload
// set so a function-pointer target type retargets to another overload in the
// set while preserving evaluation of the object expression.
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char*, ...);

struct S {
  template<class T> static constexpr int sf(T) { return 1; }
  template<class T, class U> static constexpr int sf(T, U) { return 2; }
  template<class T, class U, class V> static constexpr int sf(T, U, V) { return 3; }

  template<class T> static constexpr int mix(T) { return 30; }
  template<class T, class U> constexpr int mix(T, U) const { return 40; }

  template<class T> constexpr int mix2(T) const { return 50; }
  template<class T, class U> static constexpr int mix2(T, U) { return 60; }
  template<class T, class U, class V> static constexpr int mix2(T, U, V) { return 61; }

  template<class P> constexpr P mem_this() const {
    P p = &this->sf<int>;
    return p;
  }
  template<class P> constexpr P mem_this_qual() const {
    P p = &this->S::sf<int>;
    return p;
  }
  constexpr int mem_this_qual_nondep() const {
    int (*p)(int, long) = &this->S::sf<int>;
    return p(1, 2L);
  }
  template<class P> constexpr P mem_implicit() const {
    P p = &sf<int>;
    return p;
  }
};

constexpr S gs{};

constexpr S make_s(int &n) {
  ++n;
  return S{};
}

constexpr int take2(int (*p)(int, long)) { return p(1, 2L); }

template<class P> constexpr P g_obj() { S s{}; P p = &s.sf<int>; return p; }
template<class P> constexpr P g_obj_paren() { S s{}; P p = &(s.sf<int>); return p; }
template<class P> constexpr P g_obj_noamp() { S s{}; P p = s.sf<int>; return p; }
template<class P> constexpr P g_ptr() { S s{}; S *sp = &s; P p = &sp->sf<int>; return p; }
template<class P> constexpr P g_ptr_noamp() { S s{}; S *sp = &s; P p = sp->sf<int>; return p; }
template<class P> constexpr P g_qual_obj() { S s{}; P p = &s.S::sf<int>; return p; }
template<class P> constexpr P g_qual_ptr() { S s{}; S *sp = &s; P p = &sp->S::sf<int>; return p; }
template<class P> constexpr P g_global() { P p = &gs.sf<int>; return p; }
template<class P> constexpr P g_global_mix2() { P p = &gs.mix2<int>; return p; }
template<class P> constexpr P g_mix() { S s{}; P p = &s.mix<int>; return p; }
template<class P> constexpr P g_mix2_obj() { S s{}; P p = &s.mix2<int>; return p; }
template<class P> constexpr P g_mix2_paren() { S s{}; P p = &(s.mix2<int>); return p; }
template<class P> constexpr P g_mix2_ptr() { S s{}; S *sp = &s; P p = &sp->mix2<int>; return p; }
template<class P> constexpr P g_mix2_noamp() { S s{}; P p = s.mix2<int>; return p; }
template<class P> constexpr P g_cast() { S s{}; return static_cast<P>(&s.sf<int>); }
template<class P> constexpr P g_assign() { S s{}; P p = nullptr; p = &s.sf<int>; return p; }
template<class P> constexpr P g_ret() { S s{}; return &s.sf<int>; }
template<class T, class P> constexpr P g_dep_obj(T &t) { P p = &t.template sf<int>; return p; }
template<class T, class P> constexpr P g_dep_ptr(T *t) { P p = &t->template sf<int>; return p; }

template<class P> constexpr int g_side_effect(int a, long b) {
  int n = 0;
  P p = &make_s(n).sf<int>;
  return n * 10 + p(a, b);
}
template<class P> constexpr int g_qual_side_effect(int a, long b) {
  int n = 0;
  P p = &make_s(n).S::sf<int>;
  return n * 10 + p(a, b);
}
template<class P> constexpr int g_mix2_side_effect(int a, long b) {
  int n = 0;
  P p = &make_s(n).mix2<int>;
  return n * 100 + p(a, b);
}

constexpr int test_nondep() {
  S s{};
  S *sp = &s;
  auto a = &s.sf<int>;
  int (*p1)(int, long) = &s.sf<int>;
  int (*p2)(int, long) = &sp->sf<int>;
  int (*p3)(int, long) = &s.S::sf<int>;
  int (*p4)(int, long) = &s.mix2<int>;
  return a(1) + p1(1, 2L) + p2(1, 2L) + p3(1, 2L) + p4(1, 2L) + take2(&s.sf<int>);
}

static_assert(g_obj<int(*)(int)>()(1) == 1);
static_assert(g_obj<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_obj<int(*)(int, long, double)>()(1, 2L, 3.0) == 3);
static_assert(g_obj_paren<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_obj_noamp<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_ptr<int(*)(int)>()(1) == 1);
static_assert(g_ptr<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_ptr_noamp<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_qual_obj<int(*)(int)>()(1) == 1);
static_assert(g_qual_obj<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_qual_ptr<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_global<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_global<int(*)(int, long, double)>()(1, 2L, 3.0) == 3);
static_assert(g_global_mix2<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_global_mix2<int(*)(int, long, double)>()(1, 2L, 3.0) == 61);
static_assert(g_mix<int(*)(int)>()(1) == 30);
static_assert(g_mix2_obj<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_mix2_paren<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_mix2_ptr<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_mix2_noamp<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_cast<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_assign<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_ret<int(*)(int, long)>()(1, 2L) == 2);
static_assert(gs.mem_this<int(*)(int, long)>()(1, 2L) == 2);
static_assert(gs.mem_this_qual<int(*)(int)>()(1) == 1);
static_assert(gs.mem_this_qual<int(*)(int, long)>()(1, 2L) == 2);
static_assert(gs.mem_this_qual_nondep() == 2);
static_assert(gs.mem_implicit<int(*)(int, long)>()(1, 2L) == 2);
static_assert([] { S s{}; return g_dep_obj<S, int(*)(int, long)>(s)(1, 2L); }() == 2);
static_assert([] { S s{}; return g_dep_ptr<S, int(*)(int, long)>(&s)(1, 2L); }() == 2);
static_assert(g_side_effect<int(*)(int, long)>(1, 2L) == 12);
static_assert(g_qual_side_effect<int(*)(int, long)>(1, 2L) == 12);
static_assert(g_mix2_side_effect<int(*)(int, long)>(1, 2L) == 160);
static_assert(test_nondep() == 69);

int main() {
  int n = 0;
  auto p1 = g_obj<int(*)(int, long)>();
  int (*p2)(int, long) = &make_s(n).sf<int>;
  int (*p3)(int, long) = &make_s(n).S::sf<int>;
  int (*p4)(int, long) = &make_s(n).mix2<int>;
  if (p1(1, 2L) != 2 || p2(1, 2L) != 2 || p3(1, 2L) != 2 || p4(1, 2L) != 60 || n != 3) {
    return 1;
  }
  printf("ok\n");
  return 0;
}
