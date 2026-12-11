// A written declaration part records the classes it reads (WP-5078,
// spec/ast.md §18.14.11), as a variable's initialization does (WP-5058): a
// templated function's body (ctor-initializers included), a default
// argument, a default member initializer, an enumerator's value and an
// exception specification run under a read scope where they are written.
// Their non-dependent parts are resolved there once, for every
// specialization, so when a class they read misses (`X(Meta *)` chosen over
// `X(Other *)` by a base query of `D6`), the part's owner records it and
// every proof that reuses the part fails: the body of a class template's
// member function, constructor and member function template, a class
// template member's default argument and a non-template function's or
// class's, a default member initializer read through a variable template
// object and a non-template class's, an enumerator at namespace scope, in
// a non-template class and one counting up from a missed value, and the
// exception specification of a class template's constructor and destructor
// read by `__is_nothrow_constructible`, `__is_nothrow_destructible` and
// `__is_nothrow_convertible`. A class whose array bound or bit-field width
// read a missed class, and an enumeration whose values did, no longer have
// a fixed layout, nor does a class or enumeration whose head requested an
// alignment that did (`alignas`, GNU `aligned`, or `alignas` of such a
// class, or a partial selection under an unproved `noexcept`), nor an
// enumeration whose enum-base did. A part read first
// outside any key (`w*`) charges the same.
// The same shapes over the clean `D6C` (or a `noexcept` that reads it) stay
// complete, and so do reads that do not reach the missed part: a body's
// return type, a default argument or member initializer that is replaced,
// a sibling enumeration or enumerator, another member's exception
// specification or body, a pointer's size, a constructor choice that only
// considers a constructor template whose body missed, the size of an
// enumeration with a fixed underlying type (and a clean enum-base), an
// enumerator before one whose value missed, the members of a class whose
// head's alignment missed. An address-probe target whose
// `noexcept` read a missed class charged already and still does.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-part-reads.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
struct D6 : TrB<long>::type {};
struct D6C : TrBC<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct SC { constexpr operator D6C *() const { return nullptr; } };
struct SN { constexpr operator D6 *() const noexcept { return nullptr; } };
struct SNC { constexpr operator D6C *() const noexcept { return nullptr; } };
struct X {
  int v;
  constexpr X(Meta *) : v(1) {}
  constexpr X(Other *) : v(2) {}
};
struct Y {
  Y(Meta *) noexcept;
  Y(Other *);
};
template <class S_, S_> struct SameDecl;

// 1. Charged (`unaccounted=1`).
template <class T> struct M1 { static constexpr int g() { return X(S{}).v; } };
template <class T> using P1 = IC<int, M1<T>::g()>;
using p1 = P1<int>;
template <class T> struct M2 {
  int v;
  constexpr M2() : v(X(S{}).v) {}
};
template <class T> using P2 = IC<int, M2<T>().v>;
using p2 = P2<int>;
template <class T> struct M3 {
  template <class U> constexpr int g(U) const { return X(S{}).v; }
};
template <class T> using P3 = IC<int, M3<T>().g(0)>;
using p3 = P3<int>;
template <class T> struct M4 { static constexpr int g(int x = X(S{}).v) { return x; } };
template <class T> using P4 = IC<int, M4<T>::g()>;
using p4 = P4<int>;
constexpr int h5(int x = X(S{}).v) { return x; }
template <class T> using P5 = IC<int, h5() + 0 * sizeof(T)>;
using p5 = P5<int>;
struct M6 { static constexpr int g(int x = X(S{}).v) { return x; } };
template <class T> using P6 = IC<int, M6::g() + 0 * sizeof(T)>;
using p6 = P6<int>;
template <class T> struct Q7 { int m = X(S{}).v; };
template <class T> constexpr Q7<T> q7{};
template <class T> using P7 = IC<int, q7<T>.m>;
using p7 = P7<int>;
struct Q8 { int m = X(S{}).v; };
template <class T> using P8 = IC<int, Q8{}.m + 0 * sizeof(T)>;
using p8 = P8<int>;
enum E9 { e9 = X(S{}).v };
template <class T> using P9 = IC<int, e9 + 0 * sizeof(T)>;
using p9 = P9<int>;
struct E10 { enum { v = X(S{}).v }; };
template <class T> using P10 = IC<int, E10::v + 0 * sizeof(T)>;
using p10 = P10<int>;
template <class T> struct E11 { enum { a = X(S{}).v, b }; };
template <class T> using P11 = IC<int, E11<T>::b>;
using p11 = P11<int>;
template <class T> struct Z12 { Z12() noexcept(noexcept(Y(SN{}))); };
template <class T> using P12 = IC<bool, __is_nothrow_constructible(Z12<T>)>;
using p12 = P12<int>;
template <class T> struct Z13 { ~Z13() noexcept(noexcept(Y(SN{}))); };
template <class T> using P13 = IC<bool, __is_nothrow_destructible(Z13<T>)>;
using p13 = P13<int>;
template <class T> struct Z14 { Z14(int) noexcept(noexcept(Y(SN{}))); };
template <class T> using P14 = IC<bool, __is_nothrow_convertible(int, Z14<T>)>;
using p14 = P14<int>;
struct K15 { char a[X(S{}).v]; };
template <class T> using P15 = IC<int, sizeof(K15) + 0 * sizeof(T)>;
using p15 = P15<int>;
struct K16 {
  int a : X(S{}).v;
  int b : 31;
};
template <class T> using P16 = IC<int, sizeof(K16) + 0 * sizeof(T)>;
using p16 = P16<int>;
enum E17 { e17 = X(S{}).v == 2 ? 1 : 0x100000000LL };
template <class T> using P17 = IC<int, sizeof(E17) + 0 * sizeof(T)>;
using p17 = P17<int>;
template <class T> struct Prov18 {};
template <> struct Prov18<int> { static void f() noexcept(X(S{}).v == 1); };
template <class T> struct Has18 {
  using Sig = void (*)() noexcept;
  template <class U> static char test(SameDecl<Sig, &U::f> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<Prov18<T>>(0)) == 1);
};
template <class T> using P18 = IC<bool, Has18<T>::value>;
using p18 = P18<int>;
// Read first outside any key.
template <class T> struct M19 { static constexpr int g() { return X(S{}).v; } };
constexpr int w19 = M19<int>::g();
template <class T> using P19 = IC<int, M19<T>::g()>;
using p19 = P19<int>;
template <class T> struct Z20 { Z20() noexcept(noexcept(Y(SN{}))); };
constexpr bool w20 = __is_nothrow_constructible(Z20<int>);
template <class T> using P20 = IC<bool, __is_nothrow_constructible(Z20<T>)>;
using p20 = P20<int>;
// A requested alignment read in a class-head or enum-head (`alignas`, GNU
// `aligned`, `alignas(type-id)`), of a member class read first outside
// any key; a fixed underlying type keeps its size, not its values.
struct alignas(X(S{}).v * 8) K21 { char c; };
template <class T> using P21 = IC<int, sizeof(K21) + 0 * sizeof(T)>;
using p21 = P21<int>;
struct __attribute__((aligned(X(S{}).v * 8))) K22 { char c; };
template <class T> using P22 = IC<int, sizeof(K22) + 0 * sizeof(T)>;
using p22 = P22<int>;
struct A8 { alignas(8) char c; };
struct A16 { alignas(16) char c; };
struct KY23 : Pick<noexcept(W<long>()), A8, A16>::type {};
struct alignas(KY23) K23 { char c; };
template <class T> using P23 = IC<int, sizeof(K23) + 0 * sizeof(T)>;
using p23 = P23<int>;
enum __attribute__((aligned(X(S{}).v * 8))) E24 { e24 };
template <class T> using P24 = IC<int, alignof(E24) + 0 * sizeof(T)>;
using p24 = P24<int>;
enum E21 : long long { e21 = X(S{}).v };
template <class T> using P25 = IC<int, e21 + 0 * sizeof(T)>;
using p25 = P25<int>;
struct Out26 { struct alignas(X(S{}).v * 8) K26 { char c; }; };
constexpr int w26 = sizeof(Out26::K26);
template <class T> using P26 = IC<int, sizeof(Out26::K26) + 0 * sizeof(T)>;
using p26 = P26<int>;
// An enum-base that reads a missed class (through a template argument
// or a partial selection), in an opaque declaration and a member scoped
// enumeration.
template <int N> struct IntOf { using type = int; };
template <> struct IntOf<2> { using type = long long; };
enum Q27 : IntOf<X(S{}).v>::type { q27 };
template <class T> using P27 = IC<int, sizeof(Q27) + 0 * sizeof(T)>;
using p27 = P27<int>;
enum Q28 : Pick<noexcept(W<long>()), int, long long>::type { q28 };
template <class T> using P28 = IC<int, sizeof(Q28) + 0 * sizeof(T)>;
using p28 = P28<int>;
enum Q29 : IntOf<X(S{}).v>::type;
template <class T> using P29 = IC<int, sizeof(Q29) + 0 * sizeof(T)>;
using p29 = P29<int>;
struct H30 { enum class Q30 : IntOf<X(S{}).v>::type { a }; };
template <class T> using P30 = IC<int, sizeof(H30::Q30) + 0 * sizeof(T)>;
using p30 = P30<int>;
// A requested alignment naming a partial selection made under an unproved
// `noexcept`: the head's extent holds what its read scope cannot see.
struct alignas(Pick<noexcept(W<long>()), A8, A16>::type) K31 { char c; };
template <class T> using P31 = IC<int, sizeof(K31) + 0 * sizeof(T)>;
using p31 = P31<int>;
struct alignas(alignof(Pick<noexcept(W<long>()), A8, A16>::type)) K32 { char c; };
template <class T> using P32 = IC<int, sizeof(K32) + 0 * sizeof(T)>;
using p32 = P32<int>;
struct __attribute__((aligned(alignof(Pick<noexcept(W<long>()), A8, A16>::type)))) K33 {
  char c;
};
template <class T> using P33 = IC<int, sizeof(K33) + 0 * sizeof(T)>;
using p33 = P33<int>;
enum __attribute__((aligned(alignof(Pick<noexcept(W<long>()), A8, A16>::type)))) E34 { e34 };
template <class T> using P34 = IC<int, alignof(E34) + 0 * sizeof(T)>;
using p34 = P34<int>;
struct alignas(sizeof(Pick<noexcept(W<long>()), A8, A16>::type)) K35 { char c; };
template <class T> using P35 = IC<int, sizeof(K35) + 0 * sizeof(T)>;
using p35 = P35<int>;

// 2. Complete (`unaccounted=0`): the same shapes over the clean `D6C`, but
// for the twins over a class template member's `noexcept(noexcept(..))`
// (`CP12`-`CP14`, `CP20`), which its member declaration extent charges
// conservatively (WP-5068).
template <class T> struct CM1 { static constexpr int g() { return X(SC{}).v; } };
template <class T> using CP1 = IC<int, CM1<T>::g()>;
using cp1 = CP1<int>;
template <class T> struct CM2 {
  int v;
  constexpr CM2() : v(X(SC{}).v) {}
};
template <class T> using CP2 = IC<int, CM2<T>().v>;
using cp2 = CP2<int>;
template <class T> struct CM3 {
  template <class U> constexpr int g(U) const { return X(SC{}).v; }
};
template <class T> using CP3 = IC<int, CM3<T>().g(0)>;
using cp3 = CP3<int>;
template <class T> struct CM4 { static constexpr int g(int x = X(SC{}).v) { return x; } };
template <class T> using CP4 = IC<int, CM4<T>::g()>;
using cp4 = CP4<int>;
constexpr int ch5(int x = X(SC{}).v) { return x; }
template <class T> using CP5 = IC<int, ch5() + 0 * sizeof(T)>;
using cp5 = CP5<int>;
struct CM6 { static constexpr int g(int x = X(SC{}).v) { return x; } };
template <class T> using CP6 = IC<int, CM6::g() + 0 * sizeof(T)>;
using cp6 = CP6<int>;
template <class T> struct CQ7 { int m = X(SC{}).v; };
template <class T> constexpr CQ7<T> cq7{};
template <class T> using CP7 = IC<int, cq7<T>.m>;
using cp7 = CP7<int>;
struct CQ8 { int m = X(SC{}).v; };
template <class T> using CP8 = IC<int, CQ8{}.m + 0 * sizeof(T)>;
using cp8 = CP8<int>;
enum CE9 { ce9 = X(SC{}).v };
template <class T> using CP9 = IC<int, ce9 + 0 * sizeof(T)>;
using cp9 = CP9<int>;
struct CE10 { enum { v = X(SC{}).v }; };
template <class T> using CP10 = IC<int, CE10::v + 0 * sizeof(T)>;
using cp10 = CP10<int>;
template <class T> struct CE11 { enum { a = X(SC{}).v, b }; };
template <class T> using CP11 = IC<int, CE11<T>::b>;
using cp11 = CP11<int>;
template <class T> struct CZ12 { CZ12() noexcept(noexcept(Y(SNC{}))); };
template <class T> using CP12 = IC<bool, __is_nothrow_constructible(CZ12<T>)>;
using cp12 = CP12<int>;
template <class T> struct CZ13 { ~CZ13() noexcept(noexcept(Y(SNC{}))); };
template <class T> using CP13 = IC<bool, __is_nothrow_destructible(CZ13<T>)>;
using cp13 = CP13<int>;
template <class T> struct CZ14 { CZ14(int) noexcept(noexcept(Y(SNC{}))); };
template <class T> using CP14 = IC<bool, __is_nothrow_convertible(int, CZ14<T>)>;
using cp14 = CP14<int>;
struct CK15 { char a[X(SC{}).v]; };
template <class T> using CP15 = IC<int, sizeof(CK15) + 0 * sizeof(T)>;
using cp15 = CP15<int>;
struct CK16 {
  int a : X(SC{}).v;
  int b : 31;
};
template <class T> using CP16 = IC<int, sizeof(CK16) + 0 * sizeof(T)>;
using cp16 = CP16<int>;
enum CE17 { ce17 = X(SC{}).v == 2 ? 1 : 0x100000000LL };
template <class T> using CP17 = IC<int, sizeof(CE17) + 0 * sizeof(T)>;
using cp17 = CP17<int>;
template <class T> struct CProv18 {};
template <> struct CProv18<int> { static void f() noexcept(X(SC{}).v == 1); };
template <class T> struct CHas18 {
  using Sig = void (*)() noexcept;
  template <class U> static char test(SameDecl<Sig, &U::f> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<CProv18<T>>(0)) == 1);
};
template <class T> using CP18 = IC<bool, CHas18<T>::value>;
using cp18 = CP18<int>;
template <class T> struct CM19 { static constexpr int g() { return X(SC{}).v; } };
constexpr int cw19 = CM19<int>::g();
template <class T> using CP19 = IC<int, CM19<T>::g()>;
using cp19 = CP19<int>;
template <class T> struct CZ20 { CZ20() noexcept(noexcept(Y(SNC{}))); };
constexpr bool cw20 = __is_nothrow_constructible(CZ20<int>);
template <class T> using CP20 = IC<bool, __is_nothrow_constructible(CZ20<T>)>;
using cp20 = CP20<int>;
struct alignas(X(SC{}).v * 8) CK21 { char c; };
template <class T> using CP21 = IC<int, sizeof(CK21) + 0 * sizeof(T)>;
using cp21 = CP21<int>;
struct __attribute__((aligned(X(SC{}).v * 8))) CK22 { char c; };
template <class T> using CP22 = IC<int, sizeof(CK22) + 0 * sizeof(T)>;
using cp22 = CP22<int>;
struct CKY23 : Pick<__is_same(long, long), A8, A16>::type {};
struct alignas(CKY23) CK23 { char c; };
template <class T> using CP23 = IC<int, sizeof(CK23) + 0 * sizeof(T)>;
using cp23 = CP23<int>;
enum __attribute__((aligned(X(SC{}).v * 8))) CE24 { ce24 };
template <class T> using CP24 = IC<int, alignof(CE24) + 0 * sizeof(T)>;
using cp24 = CP24<int>;
enum CE21 : long long { ce21 = X(SC{}).v };
template <class T> using CP25 = IC<int, ce21 + 0 * sizeof(T)>;
using cp25 = CP25<int>;
struct COut26 { struct alignas(X(SC{}).v * 8) CK26 { char c; }; };
constexpr int cw26 = sizeof(COut26::CK26);
template <class T> using CP26 = IC<int, sizeof(COut26::CK26) + 0 * sizeof(T)>;
using cp26 = CP26<int>;
enum CQ27 : IntOf<X(SC{}).v>::type { cq27 };
template <class T> using CP27 = IC<int, sizeof(CQ27) + 0 * sizeof(T)>;
using cp27 = CP27<int>;
enum CQ28 : Pick<__is_same(long, long), int, long long>::type { cq28 };
template <class T> using CP28 = IC<int, sizeof(CQ28) + 0 * sizeof(T)>;
using cp28 = CP28<int>;
enum CQ29 : IntOf<X(SC{}).v>::type;
template <class T> using CP29 = IC<int, sizeof(CQ29) + 0 * sizeof(T)>;
using cp29 = CP29<int>;
struct CH30 { enum class CQ30 : IntOf<X(SC{}).v>::type { a }; };
template <class T> using CP30 = IC<int, sizeof(CH30::CQ30) + 0 * sizeof(T)>;
using cp30 = CP30<int>;
struct alignas(Pick<__is_same(long, long), A8, A16>::type) CK31 { char c; };
template <class T> using CP31 = IC<int, sizeof(CK31) + 0 * sizeof(T)>;
using cp31 = CP31<int>;
struct alignas(alignof(Pick<__is_same(long, long), A8, A16>::type)) CK32 { char c; };
template <class T> using CP32 = IC<int, sizeof(CK32) + 0 * sizeof(T)>;
using cp32 = CP32<int>;
struct __attribute__((aligned(alignof(Pick<__is_same(long, long), A8, A16>::type)))) CK33 {
  char c;
};
template <class T> using CP33 = IC<int, sizeof(CK33) + 0 * sizeof(T)>;
using cp33 = CP33<int>;
enum __attribute__((aligned(alignof(Pick<__is_same(long, long), A8, A16>::type)))) CE34 { ce34 };
template <class T> using CP34 = IC<int, alignof(CE34) + 0 * sizeof(T)>;
using cp34 = CP34<int>;
struct alignas(sizeof(Pick<__is_same(long, long), A8, A16>::type)) CK35 { char c; };
template <class T> using CP35 = IC<int, sizeof(CK35) + 0 * sizeof(T)>;
using cp35 = CP35<int>;

// 3. Reads that do not reach the missed part: complete, but for those that
// name a declaration whose member or namespace-scope declaration extent read
// it (WP-5068, WP-5062), which charge conservatively (`O2`-`O6`,
// `O10`-`O15`).
template <class T> using O1 = IC<int, sizeof(decltype(M1<T>::g()))>;
using o1 = O1<int>;
template <class T> using O2 = IC<int, M4<T>::g(5)>;
using o2 = O2<int>;
template <class T> struct Q21 { int m = X(S{}).v; };
template <class T> using O3 = IC<int, Q21<T>{5}.m>;
using o3 = O3<int>;
template <class T> struct E22 {
  enum { v = X(S{}).v };
  enum { w = 5 };
};
template <class T> using O4 = IC<int, E22<T>::w>;
using o4 = O4<int>;
template <class T> struct E23 { enum { w = 5, v = X(S{}).v }; };
template <class T> using O5 = IC<int, E23<T>::w>;
using o5 = O5<int>;
template <class T> struct Z24 {
  Z24() noexcept(noexcept(Y(SN{})));
  ~Z24() noexcept;
};
template <class T> using O6 = IC<bool, __is_nothrow_destructible(Z24<T>)>;
using o6 = O6<int>;
template <class T> struct M25 {
  static constexpr int g() { return X(S{}).v; }
  static constexpr int h() { return 7; }
};
template <class T> using O7 = IC<int, M25<T>::h()>;
using o7 = O7<int>;
template <class T> using O8 = IC<int, sizeof(K15 *) + 0 * sizeof(T)>;
using o8 = O8<int>;
// A constructor template whose body missed is still only a candidate:
// the bit is the body's, not the declaration's.
class Th9 {
public:
  Th9(Th9 &&) noexcept;
  template <class F> Th9(F, int);
};
template <class F> Th9::Th9(F, int) { (void)X(S{}).v; }
template <class T> using O9 = IC<bool, __is_constructible(Th9, T)>;
using o9 = O9<Th9 &&>;
// An enumeration with a fixed underlying type has its size whatever its
// values read.
template <class T> using O10 = IC<int, sizeof(E21) + 0 * sizeof(T)>;
using o10 = O10<int>;
// A clean enum-base: its size, and an enumerator before one whose value
// read a missed class.
enum Q32 : IntOf<X(SC{}).v>::type { q32a = 5, q32b = X(S{}).v };
template <class T> using O11 = IC<int, sizeof(Q32) + 0 * sizeof(T)>;
using o11 = O11<int>;
template <class T> using O12 = IC<int, q32a + 0 * sizeof(T)>;
using o12 = O12<int>;
// The members of a class whose head's alignment missed: a static data
// member, a nested class and an enumerator.
struct alignas(Pick<noexcept(W<long>()), A8, A16>::type) K36 {
  static constexpr int s = 5;
  struct In { char c; };
  enum { en = 3 };
};
template <class T> using O13 = IC<int, K36::s + 0 * sizeof(T)>;
using o13 = O13<int>;
template <class T> using O14 = IC<int, sizeof(K36::In) + 0 * sizeof(T)>;
using o14 = O14<int>;
template <class T> using O15 = IC<int, K36::en + 0 * sizeof(T)>;
using o15 = O15<int>;
