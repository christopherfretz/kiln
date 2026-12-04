// Mangling differential (WP-4263 Stage 2): order-independent request graph for
// unnamed local classes given a typedef linkage name inside template
// instantiations. Covers rows 1-21, 25-40, and 43 of the WP-4263 evidence
// table (verified against clang 19 and clang 22 on aarch64 and x86_64).

template <class T> int take(T) {
  static int sl = 1;
  auto nl = []() { return 2; };
  struct Loc {
    int q() { return 3; }
    virtual ~Loc() {}
  };
  Loc loc;
  return sl + nl() + loc.q();
}

template <class T> int take2(T) { return 1; }
template <class T, class U> int take_pair(T, U) { return 1; }
template <class T> auto atake(T) { return 1; }
template <class T> constexpr int ctake(T) { return 4; }
template <class T> int one(T) { return 1; }
template <class T> int two(T) { return 2; }
template <class T> int three(T) { return 3; }

// Row 6, 15, 16, 17: class template specialization members, virtual method
// reached through vtable, out-of-line `= default`, virtual base structors.
struct VBase {
  int vb = 1;
  virtual ~VBase() {}
};

template <class U> struct Box {
  Box();
  virtual ~Box() {}
  virtual int vf() {
    static int bsl = 1;
    return bsl;
  }
};
template <class U> Box<U>::Box() = default;

template <class U> struct VB : virtual VBase {
  VB() {}
  virtual ~VB() {}
  virtual int vf() { return 2; }
};

// Row 19, 20, 21, 23: variable template specializations, static data members,
// guards `_ZGV`, reference temporaries `_ZGR`, `thread_local` (`_ZTW`/`_ZTH`),
// and stored closure called in `L::g`.
template <class U> int vt = sizeof(U) + 1;
template <class U> const int &vr = 42;
template <class U> constinit int vc = 5;
template <class U> thread_local int tl = sizeof(U) + 3;
template <class U> auto vl = []() { return 9; };

template <class U> struct StaticHolder {
  static inline int iv = sizeof(U) + 2;
  static int jv;
};
template <class U> int StaticHolder<U>::jv = sizeof(U) + 3;

// Row 1, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 19, 20, 21, 23:
template <class T> auto row_main() {
  typedef struct {
    int g() {
      struct N {
        N() {}
        ~N() {}
        operator int() const { return 1; }
        int nf() {
          static int nsl = 1;
          auto nl = []() { return 1; };
          return nsl + nl();
        }
      };
      struct D {
        D() = default;
        virtual ~D() = default;
      };
      N n;
      D d;
      Box<N> b;
      VB<N> vb;
      auto gl = [](auto x) { return x + 1; };
      return take(n) + take2(*this) + b.vf() + vb.vf() + gl(1) + int(n) +
             n.nf() + vt<N> + vr<N> + vc<N> + tl<N> + vl<N>() +
             StaticHolder<N>::iv + StaticHolder<N>::jv + (sizeof(d) > 0);
    }
  } L;
  L l;
  return l.g();
}

// Row 2: non-template function -> `1L`.
inline int row2_nontemplate() {
  typedef struct {
    int g() { return 1; }
  } L;
  L l;
  return l.g();
}

// Row 3: explicit specialization -> `1L`.
template <class T> auto row3_es() { return 0; }
template <> inline auto row3_es<long>() {
  typedef struct {
    int g() { return 1; }
  } L;
  L l;
  return l.g();
}

// Row 12: generic lambda written in `L::g`, called ONLY outside -> `1L`.
template <class T> int row12_lazy_gl() {
  typedef struct {
    int x = 1;
    auto g() {
      return [](auto v) { return v; };
    }
  } L;
  L l;
  auto gl = l.g();
  return gl(l).x;
}

// Row 25 & 26: `atake` (deduced return) and `ctake` (constexpr array bound)
// instantiated in window -> `Ut_`; `sizeof(take(N4{}))` unevaluated in window,
// odr-used outside -> `1L`.
template <class T> int row25_26_deduce_const_uneval() {
  typedef struct {
    struct N2 {};
    struct N3 {};
    struct N4 {};
    int g() {
      using R = decltype(atake(N2{}));
      int arr[ctake(N3{})];
      (void)sizeof(take2(N4{}));
      return sizeof(R) + sizeof(arr);
    }
  } L;
  L l;
  return l.g() + atake(typename L::N2{}) + ctake(typename L::N3{}) +
         take2(typename L::N4{});
}

// Row 27: default argument of an `L` member, called outside -> `1L`.
template <class T> int row27_default_arg() {
  typedef struct {
    struct N {};
    int f(int x = take2(N{})) { return x; }
  } L;
  L l;
  return l.f();
}

// Row 28, 29, 30, 31: class-level NSDMI pins `two(this)` to `1L` even when
// also called in `h()` (including when declared after `h`); `three(this)` in
// `h()` only gets `Ut_`; member class `M::mm` gets `Ut_`; typedef-named member
// class `TM::tm` gets `L` as `Ut_` and `TM` as `2TM`.
template <class T> int row28_31_nsdmi_and_members() {
  typedef struct {
    struct M {
      int mm() { return 1; }
    };
    typedef struct {
      int tm() { return 2; }
    } TM;
    int h() {
      M m;
      TM t;
      return two(this) + three(this) + m.mm() + t.tm();
    }
    int pinned = two(this);
  } L;
  L l;
  return l.h() + l.pinned;
}

// Row 28, local methods: a member function of `L` (or of a member class of
// `L`) called from `L`'s default member initializer is still defined inside
// the window, so it and what it requests get `Ut_`; the row-28 pin is only
// for entities instantiated after the window.
template <class T> int row28_nsdmi_calls_method() {
  typedef struct {
    int a = init();
    int init() { return take(this) + 1; }
    int g() { return a; }
  } L;
  L l;
  return l.g();
}

template <class T> int row28_nsdmi_calls_member_class() {
  typedef struct {
    struct M {
      int m() { return take2(this); }
    };
    int b = M{}.m();
    int g() { return b; }
  } L;
  return L{}.g();
}

// Row 28, MED-2: `constexpr` local methods instantiated on use from `L`'s
// NSDMI (declared after or before the NSDMI, on a nested class, or used in
// constant evaluation inside `g()`) are still seeded in `local_methods` so
// earlier pins are dropped (`Ut_` for the method and its callees).
template <class T> constexpr int deep_ce(T) { return 7; }
template <class T> constexpr int mid_ce(T x) { return deep_ce(x) + 1; }

template <class T> int row28_nsdmi_constexpr_after() {
  typedef struct {
    int a = init();
    constexpr int init() { return mid_ce(this); }
    int g() { return a; }
  } L;
  return L{}.g();
}

template <class T> int row28_nsdmi_constexpr_before() {
  typedef struct {
    constexpr int init() { return mid_ce(this); }
    int a = init();
    int g() { return a; }
  } L;
  return L{}.g();
}

template <class T> int row28_nsdmi_constexpr_nested() {
  typedef struct {
    struct M {
      constexpr int m() const { return mid_ce(this); }
    };
    int a = M{}.m();
    int g() { return a; }
  } L;
  return L{}.g();
}

template <class T> int row28_nsdmi_constexpr_eval_in_g() {
  typedef struct {
    struct M {
      constexpr int m() const { return mid_ce(this); }
    };
    int a = init();
    constexpr int init() const { return mid_ce(this); }
    int g() {
      constexpr M m{};
      constexpr int k = m.m();
      return a + k;
    }
  } L;
  return L{}.g();
}

template <class T> int row28_nsdmi_constexpr_inner_unnamed() {
  typedef struct {
    int a = init();
    constexpr int init() const {
      typedef struct {
        constexpr int h() const { return deep_ce(this); }
      } Inner;
      return Inner{}.h() + mid_ce(this);
    }
    int g() { return a; }
  } L;
  return L{}.g();
}

// Row 32 & 33: nested `L2` inside `L1::g` -> `L2::k` and `one(*this)` suppress
// both `L1` and `L2`; `two(x)` after `L2`'s typedef suppresses `L1` only.
template <class T> int row32_33_nested_windows() {
  typedef struct {
    int g() {
      typedef struct {
        int k() { return one(*this); }
      } L2;
      L2 x;
      return x.k() + two(x);
    }
  } L1;
  L1 l;
  return l.g();
}

// Row 34: per-instance window: `L` closed (`1L`), `K` open (`Ut0_`).
template <class T> int row34_per_instance() {
  typedef struct { int a; } L;
  L l{1};
  typedef struct {
    int k(L x) { return take_pair(x, *this); }
  } K;
  K k;
  return k.k(l);
}

// Row 35: recursion `rec(L0{})` -> open window is another instance, so `L0`
// stays `1L`.
template <int D, class T> int row35_rec(T x) {
  typedef struct {
    int g(T y) {
      if constexpr (D == 1) return take2(y);
      return 0;
    }
  } L;
  L l;
  if constexpr (D == 0) return row35_rec<1>(l);
  return l.g(x);
}

// Row 36: `L` in class-template member fn, static member template, and
// non-generic lambda inside a template.
template <class T> struct CT {
  int mf() {
    typedef struct {
      int g() { return 1; }
    } L;
    return L{}.g();
  }
  template <class U> static int smf() {
    typedef struct {
      int g() { return 2; }
    } L;
    return L{}.g();
  }
  // Row 38: typedef-named member of a class template -> `1L`.
  typedef struct {
    int g() { return 3; }
  } MemberL;
};

template <class T> int row36_in_lambda() {
  auto lam = []() {
    typedef struct {
      int g() { return 1; }
    } L;
    return L{}.g();
  };
  return lam();
}

// Row 37: `L` in a namespace-scope generic lambda -> `$_0`.
auto row37_ns_gl = [](auto x) {
  typedef struct {
    int g() { return 1; }
  } L;
  return L{}.g() + x;
};

// Row 39: `typedef union` in a template -> `Ut_`.
template <class T> int row39_union() {
  typedef union {
    int a;
    int g() { return 1; }
  } U;
  U u{0};
  return u.g();
}

// Row 43: macro-expanded call in `L::g` -> `Ut_` (locations play no part).
#define CALL_TAKE(x) take2(x)
template <class T> int row43_macro() {
  typedef struct {
    int g() {
      struct N {};
      return CALL_TAKE(N{});
    }
  } L;
  return L{}.g();
}
#undef CALL_TAKE

int use_all() {
  CT<int> ct;
  CT<int>::MemberL ml;
  return row_main<int>() + row2_nontemplate() + row3_es<long>() +
         row12_lazy_gl<int>() + row25_26_deduce_const_uneval<int>() +
         row27_default_arg<int>() + row28_31_nsdmi_and_members<int>() +
         row28_nsdmi_calls_method<int>() +
         row28_nsdmi_calls_member_class<int>() +
         row28_nsdmi_constexpr_after<int>() +
         row28_nsdmi_constexpr_before<int>() +
         row28_nsdmi_constexpr_nested<int>() +
         row28_nsdmi_constexpr_eval_in_g<int>() +
         row28_nsdmi_constexpr_inner_unnamed<int>() +
         row32_33_nested_windows<int>() + row34_per_instance<int>() +
         row35_rec<0>(0) + ct.mf() + CT<int>::smf<int>() + ml.g() +
         row36_in_lambda<int>() + row37_ns_gl(1) + row39_union<int>() +
         row43_macro<int>();
}
