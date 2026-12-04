// [temp.friend], [temp.constr.decl]: constraints on a hidden friend declared
// inside a class template or a nested class of a class template are checked
// at use, not when the enclosing class is instantiated (WP-4386). Covers:
// - nested class of a class template: prefix requires (`sizeof(In)`,
//   `sizeof(typename OutF::In)`), trailing requires, type-constraint
//   (`C<sizeof(In)>`), parameter `sizeof(x)`, `offsetof(In, y)`, member
//   declared after the friend, and non-template hidden friends;
// - direct class template, partial specialization, three-level nesting,
//   out-of-line member class definition, and namespace-scoped class templates;
// - SFINAE-false overload selection (`sizeof(In) == 0` vs `sizeof(In) > 0`);
// - unused constraints that would hard-error if substituted during class
//   instantiation (`Boom<T>`, `Boom<In>`, `Boom<Other>`, incomplete `Other`);
// - distinct specializations (`OutF<int>::In`, `OutF<double>::In`) declaring
//   distinct constrained friend templates without redefinition conflict.
//@ expect: run
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24
#include <cstddef>
#include <cstdio>

template <class X> struct Boom {
  static_assert(sizeof(X) == 0, "constraint must not be instantiated with class");
};

template <class U, std::size_t N> concept AtLeastSize = (N > 0);

template <class T> struct OutF {
  struct Sib;
  struct In {
    int x = 0;
    long long y = 0;

    template <class U> requires (sizeof(In) > 0)
    friend int s6(In, U) { return 1; }

    template <class U> requires (sizeof(typename OutF::In) > 0)
    friend int s7(In, U) { return 2; }

    template <class U>
    friend int s8(In, U) requires (sizeof(In) > 0) { return 3; }

    template <class U>
    friend int s9(In, U) requires (sizeof(typename OutF::In) > 0) { return 4; }

    friend int g1(In) requires (sizeof(In) > 0) { return 5; }
    friend int g2(In) requires (sizeof(typename OutF::In) > 0) { return 6; }

    template <AtLeastSize<sizeof(In)> U>
    friend int tc(In, U) { return 7; }

    template <class U>
    friend int param_sz(In p, U) requires (sizeof(p) >= sizeof(long long)) { return 8; }

    template <class U> requires (alignof(In) >= alignof(long long))
    friend int align_fn(In, U) { return 9; }

    // `offsetof(In, y)` cannot be mangled by Itanium ABI, so verify it via a
    // `consteval` hidden friend evaluated in a `static_assert`.
    template <class U> requires (offsetof(In, y) > 0)
    friend consteval int off_ce(In, U) { return 99; }

    // SFINAE-false overloads must be rejected at use, selecting the true ones.
    template <class U> requires (sizeof(In) == 0)
    friend int pick_t(In, U) { return -1; }
    template <class U> requires (sizeof(In) > 0)
    friend int pick_t(In, U) { return 10; }

    friend int pick_nt(In) requires (sizeof(In) == 0) { return -1; }
    friend int pick_nt(In) requires (sizeof(In) > 0) { return 11; }

    // Unused friends whose constraints must not be instantiated with `In`.
    template <class U> requires (sizeof(Boom<T>) > 0)
    friend void unused_boom_t(In, U) {}
    template <class U> requires (sizeof(Boom<In>) > 0)
    friend void unused_boom_in(In, U) {}
    template <class U> requires (sizeof(Sib) > 0)
    friend int sib_ok(In, U) { return 12; }

    // Two specializations `OutF<int>::In` and `OutF<double>::In` must declare
    // distinct friend templates (`[temp.friend]/9`).
    template <class U> requires (sizeof(In) > 0)
    friend void distinct_per_spec(U) {}
  };
  struct Sib { int z; };
};

template <class T> struct Direct {
  template <class U> requires (sizeof(Direct) >= sizeof(long long))
  friend int df(Direct, U) { return 13; }

  template <class U>
  friend int df_trail(Direct, U) requires (sizeof(Direct) >= sizeof(long long)) { return 14; }

  friend int dg(Direct) requires (sizeof(Direct) >= sizeof(long long)) { return 15; }

  struct Other;
  template <class U> requires (sizeof(Other) > 0)
  friend void unused_other(Direct, U) {}
  struct Other {};
  template <class U> requires (sizeof(Boom<Other>) > 0)
  friend void unused_boom_other(Direct, U) {}

  long long payload = 0;
};

template <class T> struct Part;
template <class T> struct Part<T *> {
  int v = 0;
  template <class U> requires (sizeof(Part) > 0)
  friend int pf(Part, U) { return 16; }
};

template <class T> struct OutLine {
  struct In;
};
template <class T> struct OutLine<T>::In {
  int v = 0;
  template <class U> requires (sizeof(In) > 0)
  friend int ol(In, U) { return 17; }
};

namespace ns {
template <class T> struct A {
  template <class V> struct B {
    struct C {
      int v = 0;
      template <class U> requires (sizeof(C) > 0)
      friend int deep(C, U) { return 18; }
    };
  };
};
} // namespace ns

// H1: UnresolvedLookupExpr qualifier naming enclosing class/template (`S::B<U>`,
// `In::VT<int>`, `S::g(U{})`) must keep friends distinct across instantiations.
template <class T> struct H1S {
  template <class U> static constexpr bool B = sizeof(T) > 0 && sizeof(U) > 0;
  template <class U> static constexpr bool g(U) { return sizeof(T) > 0; }
  struct In {
    template <class X> static constexpr bool VT = sizeof(T) > 0 && sizeof(X) > 0;
    template <class U> requires In::VT<int>
    friend int h1_vt(In, U) { return 19; }
  };
  template <class U> requires H1S::B<U>
  friend int h1_b(H1S, U) { return 20; }
  template <class U> requires (H1S::g(U{}))
  friend int h1_g(H1S, U) { return 21; }
};

// H2 / r3: Lambda body and generic-lambda template head requires-clause naming
// enclosing template parameter `T` must keep friends distinct across
// instantiations (both `T`-dependent and `T`-independent friend signatures;
// `<T N = 0>` and `<class V = T>` distinctness are in
// `hidden-friend-requires-generic-lambda-ok.cpp` because clang 19/22 reject
// those valid forms).
template <class T> struct H2Lam {
  template <class U> requires ([] { return sizeof(T); }() > 0)
  friend int h2_lam(H2Lam, U) { return 22; }

  template <class U> requires ([] { return sizeof(T); }() > 0)
  friend void h2_lam_distinct(U) {}

  template <class U>
  requires ([]<class V> requires (sizeof(T) > 0) (V) { return true; }(0))
  friend void h3_lam_head_req_distinct(U) {}

  template <class U>
  requires ([]<class V> requires (sizeof(T) > 0) (V) { return true; }(0))
  friend int h3_lam_head_req(H2Lam, U) { return 24; }
};

// L5: Lazy redeclaration matching of a non-enclosing constrained friend
// operator template against an already-declared namespace-scope template
// (`match_special_template` path).
struct OpTag {};
template <class U> requires (sizeof(U) > 0)
int operator+(OpTag, U) { return 23; }
template <class T> struct OpFriend {
  template <class U> requires (sizeof(U) > 0)
  friend int operator+(OpTag, U);
};

int main() {
  constexpr OutF<int>::In ca{};
  static_assert(off_ce(ca, 1) == 99);
  OutF<int>::In a;
  OutF<double>::In b;
  (void)b;
  Direct<int> d;
  Part<int *> p;
  OutLine<int>::In o;
  ns::A<int>::B<char>::C c;
  H1S<int> h1a;
  H1S<double> h1b;
  (void)h1b;
  H1S<int>::In h1ia;
  H1S<double>::In h1ib;
  (void)h1ib;
  H2Lam<int> l1;
  H2Lam<long> l2;
  (void)l2;
  OpFriend<int> opf;
  (void)opf;

  std::printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      s6(a, 1), s7(a, 1), s8(a, 1), s9(a, 1), g1(a), g2(a), tc(a, 1),
      param_sz(a, 1), align_fn(a, 1), pick_t(a, 1), pick_nt(a), sib_ok(a, 1),
      df(d, 1), df_trail(d, 1), dg(d), pf(p, 1), ol(o, 1), deep(c, 1),
      h1_vt(h1ia, 1), h1_b(h1a, 1), h1_g(h1a, 1), h2_lam(l1, 1),
      (OpTag{} + 1), h3_lam_head_req(l1, 1));
}
