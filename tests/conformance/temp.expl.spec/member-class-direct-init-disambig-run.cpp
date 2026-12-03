// [dcl.ambig.res]/1, [temp.expl.spec]/1, /5: direct-initialization vs function
// declarator disambiguation and statement disambiguation for qualified members
// of member classes of class templates when explicit specializations, partial
// specializations, or explicit member class specializations exist.
// A member already classified as a value or type in the primary pattern must
// never be turned into Ambiguous merely because another specialization exists.
// WP-4103.
//@ std: c++20
//@ expect: run
//@ exit: 0

struct Pair {
  int a;
  int b;
  Pair(int x, int y) : a(x), b(y) {}
};

// 1. Primary template with member class + unrelated explicit specialization.
template<class T> struct X {
  struct Inner {
    static const int value = 4;
    static int get() { return 5; }
    enum { E = 6 };
    struct Type { int x = 7; };
    template<class U> struct Tpl { int x = 8; };
  };
};
template<> struct X<char> {};

// Namespace-scope variable direct-initializations (must NOT be function decls).
int ns_xv(X<int>::Inner::value);
Pair ns_xs(X<int>::Inner::value, X<long>::Inner::value);
int ns_xg(X<int>::Inner::get());
int ns_xe(X<int>::Inner::E);

// Namespace-scope function declarations (type parameters).
int ns_xf_type(X<int>::Inner::Type);
int ns_xf_named(X<int>::Inner::Type t);
int ns_xf_tpl(X<int>::Inner::Tpl<short>);
int ns_xf_tpl_named(X<int>::Inner::Tpl<short> t);
int ns_xf_inner(X<int>::Inner);

int ns_xf_type(X<int>::Inner::Type t) { return t.x; }
int ns_xf_named(X<int>::Inner::Type t) { return t.x + 1; }
int ns_xf_tpl(X<int>::Inner::Tpl<short> t) { return t.x; }
int ns_xf_tpl_named(X<int>::Inner::Tpl<short> t) { return t.x + 1; }
int ns_xf_inner(X<int>::Inner) { return 9; }

// 2. Primary template with member class + unrelated partial specialization.
template<class T> struct P {
  struct Inner {
    static const int value = 14;
    static int get() { return 15; }
    enum { E = 16 };
    struct Type { int x = 17; };
  };
};
template<class T> struct P<T*> {};

int ns_pv(P<int>::Inner::value);
Pair ns_ps(P<int>::Inner::value, P<long>::Inner::value);
int ns_pg(P<int>::Inner::get());
int ns_pe(P<int>::Inner::E);
int ns_pf(P<int>::Inner::Type);
int ns_pf(P<int>::Inner::Type t) { return t.x; }

// 3. Explicit specialization of a member class alongside primary member class,
//    including conflicting member kinds between primary and explicit spec.
template<class T> struct O {
  struct Regular {
    static const int v = 21;
    static int get() { return 22; }
    enum { E = 23 };
    struct Ty { int x = 24; };
    struct Flip { int x = 25; };
    static const int Flop = 26;
  };
};
template<> struct O<int>::Regular {
  using v = int;
  static const int w = 27;
  struct SpecTy { int x = 28; };
  static const int Flip = 29;
  struct Flop { int x = 30; };
};

int ns_ov(O<long>::Regular::v);
int ns_og_v(O<int>::Regular::v);
Pair ns_os(O<long>::Regular::v, O<short>::Regular::v);
int ns_og(O<long>::Regular::get());
int ns_oe(O<long>::Regular::E);
int ns_ow(O<int>::Regular::w);
int ns_of1(O<long>::Regular::Ty);
int ns_of2(O<int>::Regular::SpecTy);
int ns_oflip_val(O<int>::Regular::Flip);
int ns_oflip_fn(O<long>::Regular::Flip);
int ns_ofloop_val(O<long>::Regular::Flop);
int ns_ofloop_fn(O<int>::Regular::Flop);

int ns_og_v(int x) { return x + 100; }
int ns_of1(O<long>::Regular::Ty t) { return t.x; }
int ns_of2(O<int>::Regular::SpecTy t) { return t.x; }
int ns_oflip_fn(O<long>::Regular::Flip t) { return t.x; }
int ns_ofloop_fn(O<int>::Regular::Flop t) { return t.x; }

// 4. Complex non-type expression arg into forward-declared member class with
//    explicit specialization (values, functions, enumerators, types, templates).
template<int N> struct D {
  struct Regular;
};
template<> struct D<3>::Regular {
  static const int value = 31;
  static int get() { return 32; }
  enum { E = 33 };
  struct Nested { int x = 34; };
  template<class U> struct New { int x = 35; };
};

int ns_dv(D<1 + 2>::Regular::value);
int ns_dg(D<1 + 2>::Regular::get());
int ns_de(D<1 + 2>::Regular::E);
int ns_df1(D<1 + 2>::Regular::Nested);
int ns_df2(D<1 + 2>::Regular::Nested x);
int ns_df3(D<1 + 2>::Regular::New<short>);
int ns_df4(D<1 + 2>::Regular::New<short> x);

int ns_df1(D<1 + 2>::Regular::Nested t) { return t.x; }
int ns_df2(D<1 + 2>::Regular::Nested t) { return t.x + 1; }
int ns_df3(D<1 + 2>::Regular::New<short> t) { return t.x; }
int ns_df4(D<1 + 2>::Regular::New<short> t) { return t.x + 1; }

// 5. Uninstantiated partial specialization defining a forward-declared member.
template<class T> struct F {
  struct Regular;
};
template<class T> struct F<T*> {
  struct Regular {
    static const int value = 41;
    static int get() { return 42; }
    enum { E = 43 };
    struct Nested { int x = 44; };
    template<class U> struct New { int x = 45; };
  };
};

int ns_fv(F<int*>::Regular::value);
int ns_fg(F<int*>::Regular::get());
int ns_fe(F<int*>::Regular::E);
int ns_ff1(F<int*>::Regular::Nested);
int ns_ff2(F<int*>::Regular::New<short>);

int ns_ff1(F<int*>::Regular::Nested t) { return t.x; }
int ns_ff2(F<int*>::Regular::New<short> t) { return t.x; }

// 6. Two explicit member specs with conflicting kinds for the same name,
//    accessed via complex non-type expression args.
template<int N> struct C {
  struct Regular;
};
template<> struct C<3>::Regular {
  struct Mixed { int a = 51; int b = 52; };
};
template<> struct C<4>::Regular {
  static const char Mixed = 7;
};

// 7. Out-of-line constructors of member classes alongside specializations.
template<class T> struct CtorT {
  struct Inner {
    int x;
    Inner(int v);
  };
};
template<> struct CtorT<char> {};
template<> CtorT<int>::Inner::Inner(int v) : x(v) {}

template<class T> struct CtorO {
  struct Regular;
};
template<> struct CtorO<int>::Regular {
  int x;
  Regular(int v);
};
CtorO<int>::Regular::Regular(int v) : x(v) {}

int main() {
  // Check namespace-scope results.
  if (ns_xv != 4 || ns_xs.a != 4 || ns_xs.b != 4 || ns_xg != 5 || ns_xe != 6) return 1;
  if (ns_xf_type(X<int>::Inner::Type{}) != 7) return 2;
  if (ns_xf_named(X<int>::Inner::Type{}) != 8) return 3;
  if (ns_xf_tpl(X<int>::Inner::Tpl<short>{}) != 8) return 4;
  if (ns_xf_tpl_named(X<int>::Inner::Tpl<short>{}) != 9) return 5;
  if (ns_xf_inner(X<int>::Inner{}) != 9) return 6;

  if (ns_pv != 14 || ns_ps.a != 14 || ns_ps.b != 14 || ns_pg != 15 || ns_pe != 16) return 7;
  if (ns_pf(P<int>::Inner::Type{}) != 17) return 8;

  if (ns_ov != 21 || ns_og_v(ns_ov) != 121 || ns_os.a != 21 || ns_os.b != 21 || ns_og != 22 || ns_oe != 23) return 9;
  if (ns_ow != 27 || ns_oflip_val != 29 || ns_ofloop_val != 26) return 10;
  if (ns_of1(O<long>::Regular::Ty{}) != 24 || ns_of2(O<int>::Regular::SpecTy{}) != 28) return 11;
  if (ns_oflip_fn(O<long>::Regular::Flip{}) != 25 || ns_ofloop_fn(O<int>::Regular::Flop{}) != 30) return 12;

  if (ns_dv != 31 || ns_dg != 32 || ns_de != 33) return 13;
  if (ns_df1(D<1 + 2>::Regular::Nested{}) != 34 || ns_df2(D<1 + 2>::Regular::Nested{}) != 35) return 14;
  if (ns_df3(D<1 + 2>::Regular::New<short>{}) != 35 || ns_df4(D<1 + 2>::Regular::New<short>{}) != 36) return 15;

  if (ns_fv != 41 || ns_fg != 42 || ns_fe != 43) return 16;
  if (ns_ff1(F<int*>::Regular::Nested{}) != 44 || ns_ff2(F<int*>::Regular::New<short>{}) != 45) return 17;

  // Block-scope direct-initializations, function declarations, and statements.
  int bxv(X<double>::Inner::value);
  Pair bxs(X<double>::Inner::value, X<short>::Inner::value);
  int bxg(X<double>::Inner::get());
  int bxe(X<double>::Inner::E);
  int y = 3;
  (void)(X<double>::Inner::value * y);
  X<double>::Inner::value * y;
  X<double>::Inner::Type *xp = nullptr;
  int ns_xf_type(X<int>::Inner::Type);
  if (bxv != 4 || bxs.a != 4 || bxs.b != 4 || bxg != 5 || bxe != 6 || xp != nullptr) return 18;
  if (ns_xf_type(X<int>::Inner::Type{}) != 7) return 19;

  int bpv(P<double>::Inner::value);
  Pair bps(P<double>::Inner::value, P<short>::Inner::value);
  int bpg(P<double>::Inner::get());
  int bpe(P<double>::Inner::E);
  if (bpv != 14 || bps.a != 14 || bps.b != 14 || bpg != 15 || bpe != 16) return 20;

  int bov(O<double>::Regular::v);
  int ns_og_v(O<int>::Regular::v);
  Pair bos(O<double>::Regular::v, O<unsigned>::Regular::v);
  int bog(O<double>::Regular::get());
  int boe(O<double>::Regular::E);
  int bow(O<int>::Regular::w);
  int boflip_val(O<int>::Regular::Flip);
  int boflop_val(O<double>::Regular::Flop);
  if (bov != 21 || ns_og_v(bov) != 121 || bos.a != 21 || bos.b != 21 || bog != 22 || boe != 23) return 21;
  if (bow != 27 || boflip_val != 29 || boflop_val != 26) return 22;

  int bdv(D<1 + 2>::Regular::value);
  int bdg(D<1 + 2>::Regular::get());
  int bde(D<1 + 2>::Regular::E);
  D<1 + 2>::Regular::Nested bdn{};
  D<1 + 2>::Regular::New<short> bdt{};
  if (bdv != 31 || bdg != 32 || bde != 33 || bdn.x != 34 || bdt.x != 35) return 23;

  int bfv(F<double*>::Regular::value);
  int bfg(F<double*>::Regular::get());
  int bfe(F<double*>::Regular::E);
  F<double*>::Regular::Nested bfn{};
  F<double*>::Regular::New<short> bft{};
  if (bfv != 41 || bfg != 42 || bfe != 43 || bfn.x != 44 || bft.x != 45) return 24;

  // Conflicting member kinds across specializations with complex args.
  C<1 + 2>::Regular::Mixed cm{};
  int dummy = 3;
  C<2 + 2>::Regular::Mixed * dummy;
  if (cm.a != 51 || cm.b != 52) return 25;
  if (sizeof(C<1 + 2>::Regular::Mixed) != 2 * sizeof(int)) return 26;
  if (sizeof(C<2 + 2>::Regular::Mixed) != sizeof(char)) return 27;

  // Out-of-line constructors.
  CtorT<int>::Inner ci(61);
  CtorO<int>::Regular co(62);
  if (ci.x != 61 || co.x != 62) return 28;

  return 0;
}
