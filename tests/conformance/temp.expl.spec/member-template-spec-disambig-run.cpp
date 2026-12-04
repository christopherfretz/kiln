// [dcl.ambig.res]/1, [temp.expl.spec]/1: disambiguation when an explicit or
// partial specialization of a class template, member class template, CWG 727
// class-scope specialization, outer explicit specialization, member alias
// template, or nested specialization disagrees with its primary pattern.
// WP-4197.
//@ std: c++20
//@ expect: run
//@ exit: 0

// 1. Out-of-line explicit specialization of member class template:
//    primary has type `name`, spec `W1<1>::X<2>` has value `name`.
template<int N> struct W1 {
  template<int M> struct X { using name = int; };
};
template<> template<> struct W1<1>::X<2> { static constexpr int name = 7; };

int v1_kw(W1<0 + 1>::template X<1 + 1>::name);
int v1_nokw(W1<0 + 1>::X<1 + 1>::name);

// 2. Reverse direction: primary has value `name`, spec `W2<1>::X<2>` has type.
template<int N> struct W2 {
  template<int M> struct X { static constexpr int name = 9; };
};
template<> template<> struct W2<1>::X<2> { using name = int; };

int f2_kw(W2<0 + 1>::template X<1 + 1>::name);
int f2_kw(int x) { return x + 10; }
int f2_nokw(W2<0 + 1>::X<1 + 1>::name);
int f2_nokw(int x) { return x + 20; }

// 3. Direct top-level class template, both directions.
template<int M> struct TopVal { using name = int; };
template<> struct TopVal<2> { static constexpr int name = 11; };
int v3(TopVal<1 + 1>::name);

template<int M> struct TopType { static constexpr int name = 12; };
template<> struct TopType<2> { using name = int; };
int f3(TopType<1 + 1>::name);
int f3(int x) { return x + 30; }

// 4. Member class template partial specialization (out-of-line).
template<int N> struct WPartial {
  template<class T> struct X { using name = int; };
};
template<int N> template<class T> struct WPartial<N>::X<T*> {
  static constexpr int name = 13;
};
int v4(WPartial<0 + 1>::template X<int*>::name);

// 5. Class-scope explicit specialization (CWG 727).
template<int N> struct WCwg727 {
  template<int M> struct X { using name = int; };
  template<> struct X<2> { static constexpr int name = 15; };
};
int v5(WCwg727<0 + 1>::template X<1 + 1>::name);

// 6. Explicit specialization of outer class template defining its own member template.
template<int N> struct WOuter {
  template<int M> struct X { using name = int; };
};
template<> struct WOuter<1> {
  template<int M> struct X { static constexpr int name = 17; };
};
int v6(WOuter<0 + 1>::template X<1 + 1>::name);

// 7. Member alias template overridden in explicit specialization of outer template.
template<int M> struct AliasType { using name = int; };
template<int M> struct AliasVal { static constexpr int name = 19; };
template<int N> struct WAlias {
  template<int M> using X = AliasType<M>;
};
template<> struct WAlias<1> {
  template<int M> using X = AliasVal<M>;
};
int v7(WAlias<0 + 1>::template X<1 + 1>::name);

// 8. Nested member class inside specialized member class template.
template<int N> struct WInner {
  template<int M> struct X { struct Inner { using name = int; }; };
};
template<> template<> struct WInner<1>::X<2> {
  struct Inner { static constexpr int name = 21; };
};
int v8(WInner<0 + 1>::template X<1 + 1>::Inner::name);

// 9. Two-level nested specialization (extending an already-annotated scope):
//    `P<N>::Regular::New` is a value in primary, a member class template in
//    `P<3>::Regular`, and `P<3>::Regular::New<2>` overrides `T` from type to value.
template<int N> struct Deep { struct Regular; };
template<int N> struct Deep<N>::Regular { static const int New = 1; };
template<> struct Deep<3>::Regular {
  template<int M> struct New { using T = int; };
};
template<> struct Deep<3>::Regular::New<2> { static constexpr int T = 23; };
int v9(Deep<1 + 2>::Regular::New<1 + 1>::T);

// 10. Primary still selected when specialization does not match.
int f10(W1<0 + 1>::template X<2 + 2>::name);
int f10(int x) { return x + 40; }

// 11. Already-instantiated outer class template (`W<0> w;`) with in-class
//     CWG 727 member-class-template specialization (both directions).
template<int N> struct WInst1 {
  template<int M> struct X { using name = int; };
  template<> struct X<2> { static constexpr int name = 3; };
};
WInst1<0> w_inst1;
int g_inst1_type(int p) {
  WInst1<0>::X<0 + 1>::name* q = &p;
  return *q;
}
int g_inst1_val(int p) { return WInst1<0>::X<1 + 1>::name * p; }

template<int N> struct WInst2 {
  template<int M> struct X { static constexpr int name = 5; };
  template<> struct X<2> { using name = int; };
};
WInst2<0> w_inst2;
int g_inst2_type(int p) {
  WInst2<0>::X<1 + 1>::name* q = &p;
  return *q;
}
int g_inst2_val(int p) { return WInst2<0>::X<0 + 1>::name * p; }

// 12. Already-instantiated outer class template with out-of-line member spec,
//     plus outer instantiation triggered by an earlier computed-arg use.
template<int N> struct WInstOut {
  template<int M> struct X { using name = int; };
};
template<> template<> struct WInstOut<0>::X<2> { static constexpr int name = 6; };
WInstOut<0> w_inst_out;
int g_inst_out(int p) {
  WInstOut<0>::X<0 + 1>::name* q = &p;
  return *q;
}

template<int N> struct WInstLazy {
  template<int M> struct X { using name = int; };
  template<> struct X<2> { static constexpr int name = 4; };
};
int g_inst_lazy_val(int p) { return WInstLazy<0>::X<1 + 1>::name * p; }
int g_inst_lazy_type(int p) {
  WInstLazy<0>::X<0 + 1>::name* q = &p;
  return *q;
}

// 13. Specialization inheriting conflicting member from a non-dependent base.
struct BaseVal { static constexpr int name = 29; };
template<int N> struct WBase { using name = int; };
template<> struct WBase<2> : BaseVal {};
int v13(WBase<1 + 1>::name);

// 14. Base's opaque unscoped enum defined out of class before first query.
struct BaseOpaqueEnum { enum E : int; };
enum BaseOpaqueEnum::E : int { q = 31 };
template<int N> struct WOpaqueEnum { using q = int; };
template<> struct WOpaqueEnum<1> : BaseOpaqueEnum {};
int v14(WOpaqueEnum<0 + 1>::q);

// 15. Base's opaque unscoped enum defined out of class AFTER base is first queried.
struct BaseOpaqueEnumLate {
  enum E : int;
  static constexpr int early = 33;
};
template<int N> struct WOpaqueEnumLate {
  using early = int;
  using qlate = int;
};
template<> struct WOpaqueEnumLate<1> : BaseOpaqueEnumLate {};
int v15a(WOpaqueEnumLate<0 + 1>::early);
enum BaseOpaqueEnumLate::E : int { qlate = 37 };
int v15b(WOpaqueEnumLate<0 + 1>::qlate);

// 16. Derived base hiding a member of a large (>8 member) base class.
struct LargeValBase {
  static constexpr int p0 = 0, p1 = 1, p2 = 2, p3 = 3, p4 = 4, p5 = 5, p6 = 6, p7 = 7, p8 = 8;
  static constexpr int hid = 41;
};
struct HiderBase : LargeValBase {
  using hid = int;
};
template<int N> struct WHide { using hid = int; };
template<> struct WHide<1> : HiderBase {};
int f16(WHide<0 + 1>::hid x) { return x + 2; }

// 17. Computed-argument query inside an out-of-class opaque enum's own
// enumerator initializer list while later enumerators are not yet defined.
template<int N> struct WMidEnum1 { static const int a = 100; };
struct DeepMidEnum { using b = char[100]; };
struct BaseMidEnum1 : DeepMidEnum { enum E : char; };
template<> struct WMidEnum1<1> : BaseMidEnum1 {};
enum BaseMidEnum1::E : char { a = 5, c = WMidEnum1<0 + 1>::a + 1, b = 7 };

template<int N> struct WMidEnum2 { using b = int; static const int a = 100; using d = int; };
struct BaseMidEnum2 { enum E : int; };
template<> struct WMidEnum2<1> : BaseMidEnum2 {};
enum BaseMidEnum2::E : int { a = 5, c = WMidEnum2<0 + 1>::a + 1, b = 7, d = 8 };
int v17b(WMidEnum2<0 + 1>::b);
int v17d(WMidEnum2<0 + 1>::d);

int main() {
  if (v1_kw != 7) return 1;
  if (v1_nokw != 7) return 2;
  if (f2_kw(5) != 15) return 3;
  if (f2_nokw(5) != 25) return 4;
  if (v3 != 11) return 5;
  if (f3(5) != 35) return 6;
  if (v4 != 13) return 7;
  if (v5 != 15) return 8;
  if (v6 != 17) return 9;
  if (v7 != 19) return 10;
  if (v8 != 21) return 11;
  if (v9 != 23) return 12;
  if (f10(5) != 45) return 13;

  // Also verify block-scope disambiguation.
  int lv1(W1<0 + 1>::template X<1 + 1>::name);
  if (lv1 != 7) return 14;
  int lv9(Deep<1 + 2>::Regular::New<1 + 1>::T);
  if (lv9 != 23) return 15;

  if (g_inst1_type(41) != 41) return 16;
  if (g_inst1_val(7) != 21) return 17;
  if (g_inst2_type(42) != 42) return 18;
  if (g_inst2_val(7) != 35) return 19;
  if (g_inst_out(43) != 43) return 20;
  if (g_inst_lazy_val(7) != 28) return 21;
  if (g_inst_lazy_type(44) != 44) return 22;
  if (v13 != 29) return 23;
  if (v14 != 31) return 24;
  if (v15a != 33) return 25;
  if (v15b != 37) return 26;
  if (f16(40) != 42) return 27;
  if (sizeof(WMidEnum1<0 + 1>::b) != 1) return 28;
  if (sizeof(WMidEnum1<0 + 1>::b + 0) != sizeof(int)) return 29;
  if (v17b != 7) return 30;
  if (v17d != 8) return 31;

  return 0;
}
