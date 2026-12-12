// Template-head reads (spec/ast.md §18.14.11, rule H): a head's reads charge
// the extent open around its declaration. Each shape below reads a
// missed base choice (`SN<long>`'s base follows `W`'s `noexcept`), so its
// value flips with `W` (Other over `sizeof(int)`, Meta over `sizeof(long)`).
// The namespace-scope declaration extent (WP-5062) opens before the template
// head, so these readers charge (`cert=0`). `GA2` and `GD1` charge through
// the head bit (WP-5106): a missed declaration of a class template sets it,
// a missed explicit or partial specialization sets its primary template's,
// and forming a specialization name reads it. `NR::rd<char>` is the twin
// that charged before either. Section F19 holds the clean and order twins.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-head-gaps.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> T &&decl() noexcept;
template <class X> using GetMine = typename X::mine;
struct MB {
  static constexpr int v = 1;
  using q = Meta;
  using type = Meta;
};
struct OB {
  static constexpr int v = 2;
  using type = Other;
};
using q = Other;
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
constexpr int zz = sizeof(SN<long>);
template <class T> using TA = typename TrB<T>::type;

// F14. A default template argument written on another declaration than the
// defining one: an out-of-line member class template (GA), a forward
// declaration (GA2), a function template redeclaration (GA3). GA and GA3
// charge (WP-5062); GA2, a class template's forward declaration, through its
// head bit (WP-5106).
struct NA : SN<long> { template <class U, class V = type> struct In; };
template <class U, class V> struct NA::In { using mine = V; };
template <class U> using GA = GetMine<typename NA::template In<U>>;
using ga = GA<char>;
template <class U, class V = SN<long>::type> struct In2;
template <class U, class V> struct In2 { using mine = V; };
template <class U> using GA2 = GetMine<In2<U>>;
using ga2 = GA2<char>;
template <class U, class V> V fa3(U);
template <class U, class V = SN<long>::type> V fa3(U);
template <class U> using GA3 = decltype(fa3(decl<U>()));
using ga3 = GA3<char>;

// F15. Rule K in a head, an aliased type, a declaration or a variable
// initializer: the missed alias key `TA<long>` committed under it. Charged
// (WP-5062).
struct NB2 { template <class U, class V = TA<long>> struct In { using mine = V; }; };
template <class U> using GB2 = GetMine<typename NB2::template In<U>>;
using gb2 = GB2<char>;
template <class U> constexpr int vb6 = __is_same(TA<long>, Meta) ? 1 : 2;
template <class U> using GB6 = IC<int, vb6<U>>;
using gb6 = GB6<char>;
template <class U> TA<long> ff3(U);
template <class U> using GF3 = decltype(ff3(decl<U>()));
using gf3 = GF3<char>;
template <class U> using AF4 = Pick<sizeof(U) == 1, TA<long>, int>;
template <class U> using GF4 = typename AF4<U>::type;
using gf4 = GF4<char>;

// F16. Rule M at namespace scope: a member whose own declaration missed
// (`NF8::t`, `NF8::k`) found from a namespace-scope template's aliased type,
// head or initializer. Charged (WP-5062), as the same read in a member alias
// template of a non-template class (`NR::rd`) is.
struct NF8 : SN<long> {
  using t = q;
  static constexpr int k = v;
};
template <class U> using GH1 = typename Pick<sizeof(U) == 1, NF8::t, int>::type;
using gh1 = GH1<char>;
template <class U, class V = NF8::t> V fh2(U);
template <class U> using GH2 = decltype(fh2(decl<U>()));
using gh2 = GH2<char>;
template <class U> constexpr int vh3 = NF8::k;
template <class U> using GH3 = IC<int, vh3<U>>;
using gh3 = GH3<char>;
struct NR { template <class U> using rd = Pick<sizeof(U) == 1, NF8::t, int>; };
using nr = NR::rd<char>;

// F17. A variable template partial specialization's initializer (GC1) and a
// concept's constraint expression (GC2) are not replayed. Both charge
// through the namespace-scope declaration extent (WP-5062).
template <class U> constexpr int vc1 = 0;
template <class U> constexpr int vc1<U *> = SN<long>::v;
template <class U> using GC1 = IC<int, vc1<U *>>;
using gc1 = GC1<char>;
template <class U> concept CC2 = (SN<long>::v == 1);
template <class U> using GC2 = IC<bool, CC2<U>>;
using gc2 = GC2<char>;

// F18. An explicit specialization's template-argument list, in a class (GF5)
// and at namespace scope (GD1): it decides which specialization a reader
// gets. GF5 charges (WP-5062); GD1, a class's explicit specialization at
// namespace scope, through its primary template's head bit (WP-5106).
struct NF5 : SN<long> {
  template <class X> struct In { static constexpr int val = 0; };
  template <> struct In<type> { static constexpr int val = 1; };
};
template <class U> using GF5 = IC<int, NF5::In<U>::val>;
using gf5 = GF5<Other>;
template <class X> struct ES { static constexpr int val = 0; };
template <> struct ES<SN<long>::type> { static constexpr int val = 1; };
template <class U> using GD1 = IC<int, ES<U>::val>;
using gd1 = GD1<Other>;

// F19. Twins of the head bit (WP-5106). Over a fixed type, a forward
// declaration's default (CGA2) and an explicit specialization's argument
// list (CGD1) stay certified. A key committed before the explicit
// specialization that misses (GO1) stays certified: the bit is read where a
// name is formed, and a later declaration is not visible there; one
// committed after it (GO2) charges, although its argument (`char`) selects
// neither specialization (the bit covers the whole specialization set).
template <class U, class V = Meta> struct CIn2;
template <class U, class V> struct CIn2 { using mine = V; };
template <class U> using CGA2 = GetMine<CIn2<U>>;
using cga2 = CGA2<char>;
template <class X> struct CES { static constexpr int val = 0; };
template <> struct CES<Meta> { static constexpr int val = 1; };
template <class U> using CGD1 = IC<int, CES<U>::val>;
using cgd1 = CGD1<Other>;
template <class X> struct OE { static constexpr int val = 0; };
template <class U> using GO1 = IC<int, OE<U>::val>;
using go1 = GO1<char>;
template <> struct OE<SN<long>::type> { static constexpr int val = 1; };
template <class U> using GO2 = IC<int, OE<U>::val>;
using go2 = GO2<char>;

// F20. Known gaps of the head bits (spec/ast.md §18.14.11, "Known limits").
// Each value flips with `W`; the reader stays certified (`cert=1`) in the
// world where `SN<long>::type` is `Other` and charges in the other. Pinned as
// gaps, not as the rule. WP-5142 (rule S) closes GT1, GT3 and GT5 (a name
// formed, and the class completed, before an explicit specialization whose
// argument list misses: of the class, of a static data member, of a member
// class) and GN1, GN7 and GN12 (a member used without completing its class in
// the reader: a member function of an explicit specialization's primary, of
// a specialization whose pattern a missed partial specialization head chose,
// and a member alias template of one, passed as template arguments). WP-5143
// closes GI1s and GI3s (an out-of-line member definition whose owner a missed
// read chose: a partial specialization, a non-template class named through a
// missed base choice).
template <class X> struct GE1 { static constexpr bool val = false; };
using ge1m = GE1<Meta>;
template <> struct GE1<SN<long>::type> { static constexpr bool val = true; };
template <class T> using GT1 = IC<bool, T::val>;
using gt1 = GT1<ge1m>;
template <class X> struct GE3 { static const bool s; };
template <class X> constexpr bool GE3<X>::s = false;
using ge3m = GE3<Meta>;
constexpr int ge3z = sizeof(GE3<Meta>);
template <> constexpr bool GE3<SN<long>::type>::s = true;
template <class T> using GT3 = IC<bool, T::s>;
using gt3 = GT3<ge3m>;
template <class X> struct GE5 { struct In { static constexpr bool val = false; }; };
using ge5m = GE5<Meta>;
constexpr int ge5z = sizeof(GE5<Meta>);
template <> struct GE5<SN<long>::type>::In { static constexpr bool val = true; };
template <class T> using GT5 = IC<bool, T::In::val>;
using gt5 = GT5<ge5m>;
template <class X> struct GM1 { static constexpr bool f() { return false; } };
constexpr int gm1z = sizeof(GM1<Meta>);
template <> constexpr bool GM1<SN<long>::type>::f() { return true; }
template <auto F> using GN1 = IC<bool, F()>;
using gn1 = GN1<&GM1<Meta>::f>;
template <class A, class B> struct GM7 { static constexpr bool f() { return false; } };
template <class U> struct GM7<U, SN<long>::type> { static constexpr bool f() { return true; } };
template <auto F> using GN7 = IC<bool, F()>;
using gn7 = GN7<&GM7<char, Meta>::f>;
template <class A, class B> struct GM12 { template <class> using Al = Other; };
template <class U> struct GM12<U, SN<long>::type> { template <class> using Al = Meta; };
template <template <class> class TT> using GN12 = IC<bool, __is_same(TT<int>, Meta)>;
using gn12 = GN12<GM12<char, Meta>::Al>;
template <class T> concept GCE = requires { typename IC<int, T::s>; };
template <class A, class B> struct GR1 {};
template <class U> struct GR1<U, Meta> { static const int s; };
template <class U> struct GR1<U, Other> { static const int s; };
template <class U> constexpr int GR1<U, SN<long>::type>::s = 1;
template <class U> using GI1s = IC<bool, GCE<GR1<U, Meta>>>;
using gi1s = GI1s<char>;
struct GMB { static const int s; };
struct GOB { static const int s; };
using GMO = Pick<__is_same(SN<long>::type, Meta), GMB, GOB>::type;
constexpr int GMO::s = 1;
template <class U> using GI3s = IC<bool, GCE<typename Pick<sizeof(U) == 1, GMB, int>::type>>;
using gi3s = GI3s<char>;
