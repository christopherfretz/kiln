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
// specialization that misses (GO1) read the definition of `OE<char>`, which
// that bit belongs to at the end of the unit (WP-5834), so it charges as one
// committed after it (GO2) does, although its argument (`char`) selects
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

// F20. Rule S (spec/ast.md §18.14.11, WP-5142), the former known gaps of the
// head bits (WP-5106 round 4). Each value flips with `W`. Before rule S, GT1,
// GT5, GN7 and GN12 were certified in both worlds, and GT3, GN1, GI1s and
// GI3s in the world where `SN<long>::type` is `Other` only. Rule S charges
// them in both worlds: GT1, GT3 and GT5 (a name formed, and the class
// completed, before an explicit specialization whose argument list misses:
// of the class, of a static data member, of a member class) read the
// template's selection bit where the class is completed; GN1, GN7 and GN12
// (a member function of an explicit specialization's primary, of a
// specialization whose pattern a missed partial specialization head chose,
// and a member alias template of one, passed as template arguments) read the
// selection bit or mark of the member's class where the member is used;
// GI1s (an out-of-line member definition whose owner, a partial
// specialization, a missed argument chose) sets the bit of the partial's
// primary template, read where `GR1<char, Meta>` is completed. GI3s has a
// non-template class named through a missed base choice as the owner, and
// only the class that receives the member in this world is charged (the
// known limit WP-5143); a reader of a class with a constant member that has
// no value yet counts (WP-5834), so GI3s charges in both worlds too.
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

// F21. More rows of rule S (spec/ast.md §18.14.11, WP-5142), charged in both
// worlds while each value flips. P: a name formed before an explicit
// specialization whose argument list misses, the reader receiving the type
// (ST1b through an alias template, ST4 a member function, ST6 a declared-only
// class, ST10 a member class template, SF7 a static data member read by a
// member function's body). N: a member of a class specialization used
// without a completion request of its class in the reader (SN2 an explicitly
// specialized static data member, SN3 and SN13 members of an explicit
// specialization, SN4 a member of a partial specialization defined
// out of line, SN8, SN9, SN14 and SN15 members of a specialization whose
// pattern a missed partial specialization head chose, SN16 an explicitly
// specialized member class template). I: an out-of-line member declaration
// whose qualifier a missed argument chose (SI1f, SI1c, SI1m of partial
// specializations, SI2s and SI2f of explicit specializations, SI5 a member
// template partial specialization). In one world a member function is
// declared and never defined, which is the point of SI1f and SI2f. ST6's
// value flips here; clang 19 and 22 treat `SE6<Meta>` as complete in both
// worlds, so its value is not asserted. SN16's argument is spelled
// `SM16<Meta>::template In`: without `template`, no reference is recorded
// for the qualifier of a template template argument naming an explicitly
// specialized member template. Member enumerations: an enumeration's
// definition is not instantiated with its class ([temp.inst]/3), so the
// reader of an enumerator reads the selection facts of the enumeration's
// class: PC1 over a scoped member enumeration named before its explicit
// specialization (`PCm`, `PC3m` defined out of line, `PN1m` in a member
// class), PC2R and PU2R over a scoped and an unscoped member enumeration of
// a specialization whose pattern a missed partial specialization head chose.
#pragma clang diagnostic ignored "-Wundefined-inline"
template <class T, class = void> struct IsC : IC<bool, false> {};
template <class T> struct IsC<T, decltype(void(sizeof(T)))> : IC<bool, true> {};
template <class T> concept GCF = requires { typename IC<int, T::f()>; };
template <class X> struct SE1b { static constexpr bool val = false; };
template <class U> using SE1bA = SE1b<U>;
using se1bm = SE1bA<Meta>;
template <> struct SE1b<SN<long>::type> { static constexpr bool val = true; };
template <class T> using ST1b = IC<bool, T::val>;
using st1b = ST1b<se1bm>;
template <class X> struct SE4 { static constexpr bool f() { return false; } };
using se4m = SE4<Meta>;
constexpr int se4z = sizeof(SE4<Meta>);
template <> constexpr bool SE4<SN<long>::type>::f() { return true; }
template <class T> using ST4 = IC<bool, T::f()>;
using st4 = ST4<se4m>;
template <class X> struct SE6 {};
using se6m = SE6<Meta>;
template <> struct SE6<SN<long>::type>;
template <class T> using ST6 = IC<bool, IsC<T>::value>;
using st6 = ST6<se6m>;
template <class X> struct SE10 { template <class Y> struct In { static constexpr bool val = false; }; };
using se10m = SE10<Meta>::In<int>;
template <> template <class Y> struct SE10<SN<long>::type>::In { static constexpr bool val = true; };
template <class T> using ST10 = IC<bool, T::val>;
using st10 = ST10<se10m>;
template <class X> struct SH7 { static const bool s; static constexpr bool get() { return s; } };
template <class X> constexpr bool SH7<X>::s = false;
using sh7m = SH7<Meta>;
constexpr int sh7z = sizeof(SH7<Meta>);
template <> constexpr bool SH7<SN<long>::type>::s = true;
template <class T> using SF7 = IC<bool, T::get()>;
using sf7 = SF7<sh7m>;
template <class X> struct SM2 { static const bool s; };
template <class X> constexpr bool SM2<X>::s = false;
constexpr int sm2z = sizeof(SM2<Meta>);
template <> constexpr bool SM2<SN<long>::type>::s = true;
template <const bool &R> using SN2 = IC<bool, R>;
using sn2 = SN2<SM2<Meta>::s>;
template <class X> struct SM3 { static constexpr bool f() { return false; } };
template <> struct SM3<SN<long>::type> { static constexpr bool f() { return true; } };
template <auto F> using SN3 = IC<bool, F()>;
using sn3 = SN3<&SM3<Meta>::f>;
template <class A, class B> struct SM4 { static constexpr bool f() { return false; } };
template <class U> struct SM4<U, Meta> { static constexpr bool f(); };
template <class U> struct SM4<U, Other> { static constexpr bool f(); };
template <class U> constexpr bool SM4<U, SN<long>::type>::f() { return true; }
template <class U>
constexpr bool SM4<U, Pick<__is_same(SN<long>::type, Meta), Other, Meta>::type>::f() {
  return false;
}
template <auto F> using SN4 = IC<bool, F()>;
using sn4 = SN4<&SM4<char, Meta>::f>;
template <class A, class B> struct SM8 { struct In { static constexpr bool val = false; }; };
template <class U> struct SM8<U, SN<long>::type> { struct In { static constexpr bool val = true; }; };
template <class T> using SN8 = IC<bool, T::val>;
using sn8 = SN8<SM8<char, Meta>::In>;
template <class A, class B> struct SM9 { static constexpr bool s = false; };
template <class U> struct SM9<U, SN<long>::type> { static constexpr bool s = true; };
template <const bool &R> using SN9 = IC<bool, R>;
using sn9 = SN9<SM9<char, Meta>::s>;
template <class A> struct SM13 { template <class> using Al = Other; };
template <> struct SM13<SN<long>::type> { template <class> using Al = Meta; };
template <template <class> class TT> using SN13 = IC<bool, __is_same(TT<int>, Meta)>;
using sn13 = SN13<SM13<Meta>::Al>;
template <class A, class B> struct SM14 { template <class Y> static constexpr bool f() { return false; } };
template <class U> struct SM14<U, SN<long>::type> {
  template <class Y> static constexpr bool f() { return true; }
};
template <auto F> using SN14 = IC<bool, F()>;
using sn14 = SN14<&SM14<char, Meta>::f<int>>;
template <class A, class B> struct SM15 {
  template <class> struct In { static constexpr bool val = false; };
};
template <class U> struct SM15<U, SN<long>::type> {
  template <class> struct In { static constexpr bool val = true; };
};
template <template <class> class TT> using SN15 = IC<bool, TT<int>::val>;
using sn15 = SN15<SM15<char, Meta>::In>;
template <class A> struct SM16 { template <class> struct In { static constexpr bool val = false; }; };
constexpr int sm16z = sizeof(SM16<Meta>);
template <> template <class Y> struct SM16<SN<long>::type>::In { static constexpr bool val = true; };
template <template <class> class TT> using SN16 = IC<bool, TT<int>::val>;
using sn16 = SN16<SM16<Meta>::template In>;
template <class A, class B> struct SR1 {};
template <class U> struct SR1<U, Meta> {
  static constexpr int f();
  struct In;
  template <class X> struct MT;
};
template <class U> struct SR1<U, Other> {
  static constexpr int f();
  struct In;
  template <class X> struct MT;
};
template <class U> constexpr int SR1<U, SN<long>::type>::f() { return 1; }
template <class U> struct SR1<U, SN<long>::type>::In {};
template <class U> template <class X> struct SR1<U, SN<long>::type>::MT {};
template <class U> using SI1f = IC<bool, GCF<SR1<U, Meta>>>;
using si1f = SI1f<char>;
template <class U> using SI1c = IC<bool, IsC<typename SR1<U, Meta>::In>::value>;
using si1c = SI1c<char>;
template <class U> using SI1m = IC<bool, IsC<typename SR1<U, Meta>::template MT<U>>::value>;
using si1m = SI1m<char>;
template <class A> struct SR2 {};
template <> struct SR2<Meta> { static const int s; static constexpr int f(); };
template <> struct SR2<Other> { static const int s; static constexpr int f(); };
constexpr int SR2<SN<long>::type>::s = 1;
constexpr int SR2<SN<long>::type>::f() { return 1; }
template <class U> using SI2s = IC<bool, GCE<SR2<typename Pick<sizeof(U) == 1, Meta, int>::type>>>;
using si2s = SI2s<char>;
template <class U> using SI2f = IC<bool, GCF<SR2<typename Pick<sizeof(U) == 1, Meta, int>::type>>>;
using si2f = SI2f<char>;
template <class A, class B> struct SR5 {};
template <class U> struct SR5<U, Meta> { template <class X, class Y> struct MT; };
template <class U> struct SR5<U, Other> { template <class X, class Y> struct MT; };
template <class U> template <class X> struct SR5<U, SN<long>::type>::MT<X, int> {};
template <class U> using SI5 = IC<bool, IsC<typename SR5<U, Meta>::template MT<U, int>>::value>;
using si5 = SI5<char>;
template <class X> struct PCm { enum class K { a = 0 }; };
using pcm = PCm<Meta>::K;
template <> enum class PCm<SN<long>::type>::K { a = 1 };
template <class T> using PC1 = IC<int, (int)T::a>;
using pc1 = PC1<pcm>;
template <class X> struct PC3m { enum class K; };
template <class X> enum class PC3m<X>::K { a = 0 };
using pc3m = PC3m<Meta>::K;
template <> enum class PC3m<SN<long>::type>::K { a = 1 };
using pc3 = PC1<pc3m>;
template <class X> struct PN1m { struct In { enum class K { a = 0 }; }; };
using pn1m = PN1m<Meta>::In::K;
template <> enum class PN1m<SN<long>::type>::In::K { a = 1 };
using pn1 = PC1<pn1m>;
template <class A, class B> struct PC2m { enum class K { a = 0 }; };
template <class U> struct PC2m<U, SN<long>::type> { enum class K { a = 1 }; };
template <class T> using PC2R = IC<int, (int)T::a>;
using pc2r = PC2R<PC2m<char, Meta>::K>;
template <class A, class B> struct PU2m { enum K { a = 0 }; };
template <class U> struct PU2m<U, SN<long>::type> { enum K { a = 1 }; };
template <class T> using PU2R = IC<int, (int)T::a>;
using pu2r = PU2R<PU2m<char, Meta>::K>;

// F22. Twins of rule S, certified in both worlds unless said otherwise.
// Clean: readers of an explicit specialization (SKC1, SKC1s), a partial
// specialization (SKC2) and a later explicit specialization (SKA5) whose
// heads are clean, and of another specialization than one whose body misses
// (SKA4, SKA4b). Order: a key committed before the explicit specialization
// that misses (SO1) stays certified, as a use that instantiated the member
// fixes its answer; one committed after it (SO2) charges, although its
// argument selects neither specialization (the selection bit covers the
// template's whole specialization set). SO3 is a second reader of the
// specialization `ST4` read (the specialization found again, its completion
// read again): charged. PK1, PK2R and PK3 are the clean twins of the member
// enumeration rows of F21.
template <class X> struct SK1 {
  static constexpr bool f() { return true; }
  static const bool s;
};
template <class X> constexpr bool SK1<X>::s = true;
template <> struct SK1<Other> {
  static constexpr bool f() { return true; }
  static constexpr bool s = true;
};
template <auto F> using SKC1 = IC<bool, F()>;
using skc1 = SKC1<&SK1<Meta>::f>;
template <const bool &R> using SKC1s = IC<bool, R>;
using skc1s = SKC1s<SK1<Meta>::s>;
template <class A, class B> struct SK2 { static constexpr bool f() { return true; } };
template <class U> struct SK2<U, Other> { static constexpr bool f() { return true; } };
template <auto F> using SKC2 = IC<bool, F()>;
using skc2 = SKC2<&SK2<char, Meta>::f>;
template <class X> struct SK4 { static constexpr bool val = true; };
using sk4m = SK4<char>;
template <> struct SK4<int> { SN<long> m; static constexpr bool val = true; };
template <class U> using SKA4 = IC<bool, SK4<U>::val>;
using ska4 = SKA4<char>;
template <class T> using SKA4b = IC<bool, T::val>;
using ska4b = SKA4b<sk4m>;
template <class X> struct SK5 { static constexpr bool val = true; };
using sk5m = SK5<Meta>;
template <> struct SK5<Other> { static constexpr bool val = true; };
template <class T> using SKA5 = IC<bool, T::val>;
using ska5 = SKA5<sk5m>;
template <class X> struct SOM { static constexpr bool f() { return false; } };
template <auto F> using SO1 = IC<bool, F()>;
using so1 = SO1<&SOM<char>::f>;
template <> constexpr bool SOM<SN<long>::type>::f() { return true; }
template <auto F> using SO2 = IC<bool, F()>;
using so2 = SO2<&SOM<char>::f>;
template <class T> using SO3 = IC<bool, T::f()>;
using so3 = SO3<se4m>;
template <class X> struct PK1m { enum class K { a = 0 }; };
using pk1m = PK1m<Meta>::K;
template <> enum class PK1m<Other>::K { a = 0 };
template <class T> using PK1 = IC<int, (int)T::a>;
using pk1 = PK1<pk1m>;
template <class A, class B> struct PK2m { enum class K { a = 0 }; };
template <class U> struct PK2m<U, Other> { enum class K { a = 0 }; };
template <class T> using PK2R = IC<int, (int)T::a>;
using pk2r = PK2R<PK2m<char, Meta>::K>;
template <class X> struct PK3m { enum class K; };
template <class X> enum class PK3m<X>::K { a = 0 };
using pk3m = PK3m<Meta>::K;
template <> enum class PK3m<Other>::K { a = 0 };
template <class T> using PK3 = IC<int, (int)T::a>;
using pk3 = PK3<pk3m>;
