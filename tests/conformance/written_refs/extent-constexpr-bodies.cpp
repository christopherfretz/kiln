// A constant evaluation reads the bodies of the functions it calls (spec/ast.md
// §18.14.11). The parsed body of a `constexpr` function has a body extent of its
// own, outside its class's extent: a miss there puts the function in
// `body_miss`, and every evaluation that reaches the function charges. A call
// of a function whose definition is not dependent is walked with the bodies it
// reaches (its body closure). Section 1 charges (`unaccounted=1`): a static
// member of a non-template class and of a class template, a non-static member
// called on a constant object, a namespace-scope function named directly and
// through a member, a call chain written before its callees, a body evaluated
// before the key, a virtual call through a non-template function, a template
// whose body reads the miss non-dependently, a default member initializer, a
// default argument and a class template member whose body is first
// instantiated by the evaluation. Section 2 stays complete: the clean twins
// (bodies that read only fully keyed specializations), a sibling whose body
// missed, a reader of the class's declarations, and a non-`constexpr` body.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-constexpr-bodies.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
// `TrB<long>` reads an unkeyed `noexcept` (`extent_miss`); `Pick<...>` is clean.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };

// The charged keys' value: `TrB<long>::type` is `Other`.
constexpr int EXP = 2;

template <class T> using FX = IC<int, T::f()>;
template <class T> using FY = IC<int, T{}.g()>;
template <class T> using FZ = IC<int, sizeof(T) * 0 + 7>;
template <class T> using FW = IC<int, T{}.v>;

// 1. Charged.
struct N2 { static constexpr int f() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
using n2 = FX<N2>;
static_assert(n2::value == EXP);
template <class U> struct D2 { static constexpr int f() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
using d2 = FX<D2<int>>;
static_assert(d2::value == EXP);
struct N4 { constexpr int g() const { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
using n4 = FY<N4>;
static_assert(n4::value == EXP);
constexpr int ff() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; }
template <class T> using FF = IC<int, sizeof(T) * 0 + ff()>;
using n5 = FF<int>;
static_assert(n5::value == EXP);
struct N6 { static constexpr int f() { return ff(); } };
using n6 = FX<N6>;
static_assert(n6::value == EXP);
struct N7 {
  static constexpr int f() { return a() + 0; }
  static constexpr int a() { return b(); }
  static constexpr int b() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; }
};
using n7 = FX<N7>;
static_assert(n7::value == EXP);
struct N8 { static constexpr int f() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
constexpr int c8 = N8::f();
static_assert(c8 == EXP);
using n8 = FX<N8>;
static_assert(n8::value == EXP);
struct VB { constexpr virtual int g() const { return 0; } };
struct VD : VB { constexpr int g() const override { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
constexpr int vcall(const VB &b) { return b.g(); }
struct NV { static constexpr int f() { VD d; return vcall(d); } };
using nv = FX<NV>;
static_assert(nv::value == EXP);
template <class T> constexpr int tg() { return sizeof(T) * 0 + (__is_same(TrB<long>::type, Meta) ? 1 : 2); }
template <class T> using FT = IC<int, tg<T>()>;
using nt = FT<int>;
static_assert(nt::value == EXP);
struct SI { int v = N2::f(); };
using ni = FW<SI>;
static_assert(ni::value == EXP);
struct SA { static constexpr int f(int x = N2::f()) { return x; } };
using na = FX<SA>;
static_assert(na::value == EXP);
template <class U> struct D4 { static constexpr int f() { return N8::f(); } };
using d4 = FX<D4<int>>;
static_assert(d4::value == EXP);

// 2. Complete.
constexpr int cf() { return __is_same(Pick<true, Meta, Other>::type, Meta) ? 1 : 2; }
struct NC { static constexpr int f() { return __is_same(Pick<true, Meta, Other>::type, Meta) ? 1 : 2; } };
using nc = FX<NC>;
static_assert(nc::value == 1);
template <class U> struct DC { static constexpr int f() { return __is_same(Pick<false, Meta, Other>::type, Meta) ? 1 : 2; } };
using dc = FX<DC<int>>;
static_assert(dc::value == 2);
struct NC4 { constexpr int g() const { return cf(); } };
using nc4 = FY<NC4>;
static_assert(nc4::value == 1);
template <class T> using FCF = IC<int, sizeof(T) * 0 + cf()>;
using nc5 = FCF<int>;
static_assert(nc5::value == 1);
struct NC7 {
  static constexpr int f() { return a() + 0; }
  static constexpr int a() { return cf(); }
};
using nc7 = FX<NC7>;
static_assert(nc7::value == 1);
struct KB { constexpr virtual int g() const { return 5; } };
struct KD : KB { constexpr int g() const override { return 6; } };
constexpr int kcall(const KB &b) { return b.g(); }
struct NCV { static constexpr int f() { KD d; return kcall(d); } };
using ncv = FX<NCV>;
static_assert(ncv::value == 6);
struct SIC { int v = NC::f(); };
using nci = FW<SIC>;
static_assert(nci::value == 1);
struct N9 {
  using tag = int;
  static constexpr int f() { return 3; }
  static constexpr int g() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; }
};
using n9 = FX<N9>;
static_assert(n9::value == 3);
template <class T> using Tag = IC<int, sizeof(typename T::tag)>;
using t9 = Tag<N9>;
static_assert(t9::value == sizeof(int));
struct LB { using tag = int; static constexpr int f() { return 4; } void h() { (void)sizeof(TrB<long>::type); } };
using lb = FX<LB>;
static_assert(lb::value == 4);
using lt = Tag<LB>;
using nz = FZ<N2>;
static_assert(nz::value == 7);
