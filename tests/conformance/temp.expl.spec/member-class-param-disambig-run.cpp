// [dcl.ambig.res]/1, [stmt.ambig], [temp.expl.spec]/1: direct-initialization
// vs function-declarator and statement disambiguation when lookahead cannot
// resolve a template specialization qualifier read-only (disagreeing explicit
// specializations, primary vs explicit member override, computed NTTP args,
// `decltype(...)` args, partial specializations, default template arguments,
// multi-level nested member class paths, and nested inner classes).
// WP-4149.
//@ std: c++20
//@ expect: run
//@ exit: 0

struct S {
  int v;
  S(int x) : v(x) {}
  S(int x, int y) : v(x + y) {}
};

// 1. Disagreeing explicit member specializations with computed NTTP args.
template<int N> struct O {
  struct Regular;
};
template<> struct O<1>::Regular {
  static const int name = 11;
  static int get() { return 12; }
  enum { E = 13 };
  struct Inner {
    static const int val = 91;
  };
  template<class U> struct New {
    int x = 71;
  };
};
template<> struct O<2>::Regular {
  using name = int;
  struct get { int x; };
  using E = double;
  struct Inner {
    using val = int;
  };
  static const int New = 1;
};

S ns_s1(O<0 + 1>::Regular::name);
int ns_v1(O<0 + 1>::Regular::name);
int ns_g1(O<0 + 1>::Regular::get());
int ns_e1(O<0 + 1>::Regular::E);
S ns_pair(O<0 + 1>::Regular::name, O<0 + 1>::Regular::name);
S ns_inner_v(O<0 + 1>::Regular::Inner::val);
S ns_new_lt(O<0 + 2>::Regular::New < 5);

S ns_f1(O<0 + 2>::Regular::name);
int ns_f2(O<0 + 2>::Regular::name);
S ns_inner_f(O<0 + 2>::Regular::Inner::val);
S ns_new_fn(O<0 + 1>::Regular::New<short>);

S ns_f1(int x) { return S(x + 100); }
int ns_f2(int x) { return x + 200; }
S ns_inner_f(int x) { return S(x + 250); }
S ns_new_fn(O<1>::Regular::New<short> n) { return S(n.x); }

// 2. Primary pattern defined AND explicit member specialization overrides with
//    the opposite kind, accessed via computed NTTP args.
template<int N> struct P {
  struct Regular {
    using name = int;
    static const int flip = 21;
  };
};
template<> struct P<1>::Regular {
  static const int name = 22;
  using flip = int;
};

S ns_ps1(P<0 + 1>::Regular::name);
S ns_pf1(P<0 + 2>::Regular::name);
S ns_pflip_f(P<0 + 1>::Regular::flip);
S ns_pflip_v(P<0 + 2>::Regular::flip);

S ns_pf1(int x) { return S(x + 300); }
S ns_pflip_f(int x) { return S(x + 400); }

// 3. `decltype(ip)` type arguments (explicit member specs & partial specs).
int ip = 0;
long lp = 0;
template<class T> struct DT {
  struct Regular;
};
template<> struct DT<int>::Regular {
  static const int name = 31;
};
template<> struct DT<long>::Regular {
  using name = int;
};

S ns_dt_v(DT<decltype(ip)>::Regular::name);
S ns_dt_f(DT<decltype(lp)>::Regular::name);
S ns_dt_f(int x) { return S(x + 500); }

template<class T> struct DTP {
  struct Regular;
};
template<class T> struct DTP<T*> {
  struct Regular {
    static const int name = 32;
  };
};
template<> struct DTP<long*>::Regular {
  using name = int;
};
int* ipp = nullptr;
long* lpp = nullptr;

S ns_dtp_v(DTP<decltype(ipp)>::Regular::name);
S ns_dtp_f(DTP<decltype(lpp)>::Regular::name);
S ns_dtp_f(int x) { return S(x + 600); }

// 4. Default template arguments (1 arg written while spec has 2 canonical args).
template<class T, class A = void> struct Def {
  struct Regular;
};
template<> struct Def<int, void>::Regular {
  static const int name = 41;
};
template<> struct Def<long, void>::Regular {
  using name = int;
};

S ns_def_v(Def<int>::Regular::name);
S ns_def_f(Def<long>::Regular::name);
S ns_def_f(int x) { return S(x + 700); }

// 5. Multi-level nested member class path: `Nest<N>::Mid::Regular::name`.
template<int N> struct Nest {
  struct Mid {
    struct Regular;
  };
};
template<> struct Nest<1>::Mid::Regular {
  static const int name = 51;
};
template<> struct Nest<2>::Mid::Regular {
  using name = int;
};

S ns_nest_v(Nest<0 + 1>::Mid::Regular::name);
S ns_nest_f(Nest<0 + 2>::Mid::Regular::name);
S ns_nest_f(int x) { return S(x + 800); }

// 6. Second parameter after an ambiguous first parameter `Tag(x)` / `int(1)`.
struct Tag {
  int x;
};
S ns_second_v(int(1), O<0 + 1>::Regular::name);
S ns_second_f(Tag(x), O<0 + 2>::Regular::name);
S ns_second_f(Tag t, int y) { return S(t.x + y); }

// 7. Named `constexpr` integral constants in template arguments.
constexpr int kOne = 1;
constexpr int kTwo = 2;
S ns_kn_v(O<kOne>::Regular::name);
S ns_kn_f(O<kTwo>::Regular::name);
S ns_kn_f(int x) { return S(x + 900); }

// 8. `sizeof(int(O<0+1>::Regular::name))` (functional cast vs function type).
static_assert(sizeof(int(O<0 + 1>::Regular::name)) == sizeof(int));

// 9. Inside a template: both non-dependent and dependent arguments.
template<int K>
int in_template() {
  S s1(O<0 + 1>::Regular::name);
  S s2(O<K>::Regular::name);
  return s1.v + s2.v;
}

// 10. Inside a late-parsed in-class member function body.
struct Holder {
  int run() {
    S s(O<0 + 1>::Regular::name);
    S ns_f1(O<0 + 2>::Regular::name);
    return s.v + ns_f1(2).v;
  }
};

int main() {
  if (ns_s1.v != 11 || ns_v1 != 11 || ns_g1 != 12 || ns_e1 != 13 || ns_pair.v != 22) return 1;
  if (ns_inner_v.v != 91 || ns_new_lt.v != 1) return 2;
  if (ns_f1(1).v != 101 || ns_f2(2) != 202 || ns_inner_f(3).v != 253) return 3;
  if (ns_new_fn(O<1>::Regular::New<short>{}).v != 71) return 4;

  if (ns_ps1.v != 22 || ns_pf1(3).v != 303 || ns_pflip_f(4).v != 404 || ns_pflip_v.v != 21)
    return 5;

  if (ns_dt_v.v != 31 || ns_dt_f(5).v != 505) return 6;
  if (ns_dtp_v.v != 32 || ns_dtp_f(6).v != 606) return 7;
  if (ns_def_v.v != 41 || ns_def_f(7).v != 707) return 8;
  if (ns_nest_v.v != 51 || ns_nest_f(8).v != 808) return 9;
  if (ns_second_v.v != 12 || ns_second_f(Tag{3}, 4).v != 7) return 10;
  if (ns_kn_v.v != 11 || ns_kn_f(9).v != 909) return 11;
  if (in_template<1>() != 22) return 12;
  if (Holder{}.run() != 113) return 13;

  // Block-scope direct-initializations and local function declarations.
  S bs1(O<0 + 1>::Regular::name);
  int bv1(O<0 + 1>::Regular::name);
  int bg1(O<0 + 1>::Regular::get());
  int be1(O<0 + 1>::Regular::E);
  S bpair(O<0 + 1>::Regular::name, O<0 + 1>::Regular::name);
  S binner_v(O<0 + 1>::Regular::Inner::val);
  S bnew_lt(O<0 + 2>::Regular::New < 5);
  S ns_f1(O<0 + 2>::Regular::name);
  S ns_inner_f(O<0 + 2>::Regular::Inner::val);
  if (bs1.v != 11 || bv1 != 11 || bg1 != 12 || be1 != 13 || bpair.v != 22) return 14;
  if (binner_v.v != 91 || bnew_lt.v != 1 || ns_f1(1).v != 101 || ns_inner_f(3).v != 253) return 15;

  S bps1(P<0 + 1>::Regular::name);
  S ns_pf1(P<0 + 2>::Regular::name);
  S ns_pflip_f(P<0 + 1>::Regular::flip);
  S bpflip_v(P<0 + 2>::Regular::flip);
  if (bps1.v != 22 || ns_pf1(3).v != 303 || ns_pflip_f(4).v != 404 || bpflip_v.v != 21) return 16;

  S bdt_v(DT<decltype(ip)>::Regular::name);
  S ns_dt_f(DT<decltype(lp)>::Regular::name);
  S bdtp_v(DTP<decltype(ipp)>::Regular::name);
  S ns_dtp_f(DTP<decltype(lpp)>::Regular::name);
  if (bdt_v.v != 31 || ns_dt_f(5).v != 505 || bdtp_v.v != 32 || ns_dtp_f(6).v != 606) return 17;

  S bdef_v(Def<int>::Regular::name);
  S ns_def_f(Def<long>::Regular::name);
  S bnest_v(Nest<0 + 1>::Mid::Regular::name);
  S ns_nest_f(Nest<0 + 2>::Mid::Regular::name);
  if (bdef_v.v != 41 || ns_def_f(7).v != 707 || bnest_v.v != 51 || ns_nest_f(8).v != 808) return 18;

  // Block-scope statements: multiplication vs pointer declaration.
  int mul = 3;
  O<0 + 1>::Regular::name * mul;
  O<0 + 2>::Regular::name * ptr1 = nullptr;
  P<0 + 1>::Regular::name * mul;
  P<0 + 2>::Regular::name * ptr2 = nullptr;
  if (ptr1 != nullptr || ptr2 != nullptr) return 19;

  return 0;
}
