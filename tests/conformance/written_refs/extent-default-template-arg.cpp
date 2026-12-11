// Default template arguments (WP-5085, spec/ast.md §18.14.11): a key that
// forms a specialization from a default takes the charge of the default's
// own DefaultArg key. The default's value is in the specialization's
// identity, so a static member initialized from it, a partial specialization
// it selects or a type read from it is pure in the specialization; before,
// only a reader following the delegation saw the miss. Section 1 reads each
// default kind through an alias, section 2 fills one under the other key
// kinds; both charge, and flip with `W`'s `sizeof(int)` (the Rust twins).
// Section 3 stays complete: an explicit argument where the default would go
// (also for a specialization the default formed), and defaults that read only
// keyed specializations.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-default-template-arg.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct Id { using type = T; };
template <class T> struct G {
  static constexpr int g() { return __is_same(typename TrB<T>::type, Meta) ? 1 : 2; }
};
#define DFLT (__is_same(typename TrB<T>::type, Meta) ? 1 : 2)
#ifndef EXP
#define EXP 2 // 1 when `W` compares with `sizeof(long)`
#endif

// 1. Each default kind, read through an alias.
template <class T, int V = DFLT> struct SN { static constexpr int value = V; };
template <class T, class U = typename TrB<T>::type> struct ST {
  static constexpr int value = __is_same(U, Meta) ? 1 : 2;
};
template <class X> struct Sel { template <class Y> struct tt : IC<int, 1> {}; };
template <> struct Sel<Other> { template <class Y> struct tt : IC<int, 2> {}; };
template <class T, template <class> class TT = Sel<typename TrB<T>::type>::template tt>
struct STT { static constexpr int value = TT<T>::value; };
template <class T, int V = T::g()> struct SG { static constexpr int value = V; };
template <class T, int V = DFLT> struct SI;
template <class T, int V> struct SI { static constexpr int value = V; };
template <class T, int V = DFLT> struct SP { static constexpr int value = 0; };
template <class T> struct SP<T, 1> { static constexpr int value = 1; };
template <class T> struct SP<T, 2> { static constexpr int value = 2; };
template <class X> struct O {
  template <class T, int V = DFLT> struct M { static constexpr int value = V; };
};
template <class T, int V = DFLT> using AT = IC<int, V>;
template <class T, int V = DFLT> constexpr int vt = V;
template <class T, int V = DFLT> constexpr int fn() { return V; }
template <class T, int V = DFLT> struct SR { static constexpr int value = V; };
using warm = SR<long>;

template <class T> using AN = IC<int, SN<T>::value>;
template <class T> using ATy = IC<int, ST<T>::value>;
template <class T> using ATt = IC<int, STT<T>::value>;
template <class T> using AG = IC<int, SG<G<T>>::value>;
template <class T> using AI = IC<int, SI<T>::value>;
template <class T> using AP = IC<int, SP<T>::value>;
template <class T> using AM = IC<int, O<int>::template M<T>::value>;
template <class T> using AA = IC<int, AT<T>::value>;
template <class T> using AV = IC<int, vt<T>>;
template <class T> using AF = IC<int, fn<T>()>;
template <class T> using AR = IC<int, SR<T>::value>;
using a1 = AN<long>;
using a2 = ATy<long>;
using a3 = ATt<long>;
using a4 = AG<long>;
using a5 = AI<long>;
using a6 = AP<long>;
using a7 = AM<long>;
using a8 = AA<long>;
using a9 = AV<long>;
using a10 = AF<long>;
using a11 = AR<long>;
static_assert(a1::value == EXP && a2::value == EXP && a3::value == EXP && a4::value == EXP);
static_assert(a5::value == EXP && a6::value == EXP && a7::value == EXP && a8::value == EXP);
static_assert(a9::value == EXP && a10::value == EXP && a11::value == EXP && warm::value == EXP);

// 2. The other key kinds filling the default.
template <class T> struct B : IC<int, SN<T>::value> {};
template <class T> concept C1 = SN<T>::value == 1;
template <class T, int V2 = SN<T>::value> struct D { static constexpr int value = V2; };
template <class T, class = void> struct P { static constexpr int value = 0; };
template <class T> struct P<T, decltype(void(IC<int, SN<T>::value>{}))> {
  static constexpr int value = SN<T>::value;
};
template <class T, IC<int, SN<T>::value> X = {}> struct N {
  static constexpr int value = decltype(X)::value;
};
static_assert(B<long>::value == EXP && C1<long> == (EXP == 1) && D<long>::value == EXP);
static_assert(P<long>::value == EXP && N<long>::value == EXP);

// 3. Complete: an explicit argument, and clean defaults.
template <class T> using AE = IC<int, SN<T, 1>::value>;
template <class T> using AE2 = IC<int, SN<T, 2>::value>;
template <class T, class U = typename Id<T>::type> struct CT {
  static constexpr int value = __is_same(U, long) ? 1 : 2;
};
template <class T, int V = Id<IC<int, sizeof(T)>>::type::value> struct CN {
  static constexpr int value = V;
};
template <class T> using ACT = IC<int, CT<T>::value>;
template <class T> using ACN = IC<int, CN<T>::value>;
template <class T> struct CB : IC<int, CN<T>::value> {};
using e1 = AE<long>;
using e2 = AE2<long>;
using c1 = ACT<long>;
using c2 = ACN<long>;
static_assert(e1::value == 1 && e2::value == 2 && c1::value == 1);
static_assert(c2::value == sizeof(long) && CB<long>::value == sizeof(long));

// 4. A key that fails after filling the default is charged as well: a
// partial match, an alias in a partial specialization's argument, and a
// function template deduction, passed or failed. Over a clean default they
// stay complete.
template <bool B, class T = void> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T, class = void> struct PR { static constexpr int value = 0; };
template <class T> struct PR<T, typename EI<SN<T>::value == 1>::type> {
  static constexpr int value = 1;
};
template <class T> using FL = typename EI<SN<T>::value == 1>::type;
template <class T, class = void> struct HF { static constexpr int value = 0; };
template <class T> struct HF<T, FL<T>> { static constexpr int value = 1; };
template <class T> auto fd(T) -> typename EI<SN<T>::value == 1, int>::type;
long fd(...);
static_assert(PR<long>::value == (EXP == 1) && HF<long>::value == (EXP == 1));
static_assert(__is_same(decltype(fd(1L)), int) == (EXP == 1));
template <class T, class = void> struct PRC { static constexpr int value = 0; };
template <class T> struct PRC<T, typename EI<CN<T>::value == 4>::type> {
  static constexpr int value = 1;
};
template <class T> using FLC = typename EI<CN<T>::value == 4>::type;
template <class T, class = void> struct HFC { static constexpr int value = 0; };
template <class T> struct HFC<T, FLC<T>> { static constexpr int value = 1; };
template <class T> auto fdc(T) -> typename EI<CN<T>::value == 4, int>::type;
long fdc(...);
static_assert(PRC<long>::value == 0 && HFC<long>::value == 0);
static_assert(__is_same(decltype(fdc(1L)), long));
