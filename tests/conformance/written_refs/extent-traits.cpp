// Builtin type traits accounted through the extents they read (WP-5033,
// spec/ast.md §18.14.11). T1 class-property and T2 operation traits are
// complete when every class completion, lazily formed member and exception
// specification they read is accounted for: a non-template class, a clean
// specialization, inaccessible and deleted constructors. A trait charges
// through an unkeyed noexcept-dependent member, conversion, default member
// initializer, base destructor, defaulted `==` or inheriting constructor,
// on first use and on reuse (M3), and T3 traits stay charged.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-traits.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> constexpr int f() noexcept(sizeof(T) > 1) { return 0; }

struct Plain { Plain(int); };
template <class T> struct CleanBox { T x; CleanBox(T); };
class Priv { Priv(int); };
template <class T> class PrivT { PrivT(T); };
struct Del { Del(int) = delete; };
template <class T> struct DelT { DelT(T) = delete; };
template <class T> struct Poly { virtual ~Poly(); };
template <class T> struct Derived : CleanBox<T> {};
template <class T> struct NsdmiClean { int x = 1; };
template <class T> struct EqC { int a; bool operator==(const EqC &) const = default; };
struct UsesEqC { UsesEqC(bool b = EqC<int>{} == EqC<int>{}); };
template <class T> struct IBc { IBc(int) noexcept; };
template <class T> struct IDc : IBc<T> { using IBc<T>::IBc; };

template <class T> struct NoexMem { W<T> w; };
template <class T> struct ConvOp { operator int() const noexcept(sizeof(T) > 1); };
template <class T> struct Nsdmi { int x = f<T>(); };
template <class T> struct NsdmiFixed { int x = f<int>(); };
template <class T> struct BDtor { ~BDtor() noexcept(sizeof(T) > 1); };
template <class T> struct DDtor : BDtor<T> {};
template <class T> struct EqM { int a; bool operator==(const EqM &) const noexcept(sizeof(T) > 1); };
template <class T> struct EqD { EqM<T> m; bool operator==(const EqD &) const = default; };
struct UsesEqD { UsesEqD(bool b = EqD<int>{} == EqD<int>{}); };
template <class T> struct IB { IB(int) noexcept(sizeof(T) > 1); };
template <class T> struct ID : IB<T> { using IB<T>::IB; };
template <class T> struct Unk { using tag = IC<bool, noexcept(W<T>())>; Unk(int); };
template <class T> struct DM { template <class U = T, bool B = noexcept(W<U>())> DM(); };
template <class T> struct HasDM { DM<T> d; };
template <class T> struct IDm : IBc<T> { using IBc<T>::IBc; DM<T> dm; };
template <class T> struct EqT {
  template <class U = T, bool B = noexcept(W<U>())> bool operator==(const EqT &) const;
};
template <class T> struct OL { EqT<T> m; bool operator==(const OL &) const; };
template <class T> bool OL<T>::operator==(const OL &) const = default;
template struct OL<int>;
template <class T> struct Wrap { T t; };

template <class T, class A> using Ctor = IC<bool, __is_constructible(T, A)>;
template <class T, class A> using Ctor2 = IC<bool, __is_constructible(T, A)>;
template <class T> using Ctor0 = IC<bool, __is_constructible(T)>;
template <class T> using Ctor0b = IC<bool, __is_constructible(T)>;
template <class T> using NtCtor0 = IC<bool, __is_nothrow_constructible(T)>;
template <class T, class A> using NtCtor = IC<bool, __is_nothrow_constructible(T, A)>;
template <class T, class A> using Asg = IC<bool, __is_assignable(T, A)>;
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class F, class T> using NtConv = IC<bool, __is_nothrow_convertible(F, T)>;
template <class F, class A> using Inv = IC<bool, __is_invocable(F, A)>;
template <class T> using Empty = IC<bool, __is_empty(T)>;
template <class T> using Empty2 = IC<bool, __is_empty(T)>;
template <class T> using Final = IC<bool, __is_final(T)>;
template <class T> using TrivCopy = IC<bool, __is_trivially_copyable(T)>;
template <class T> using NtDtor = IC<bool, __is_nothrow_destructible(T)>;
template <class T> using PolyT = IC<bool, __is_polymorphic(T)>;
template <class B, class D> using BaseOf = IC<bool, __is_base_of(B, D)>;
template <class T> using EqTriv = IC<bool, __is_trivially_equality_comparable(T)>;
template <class T> using Struct = IC<bool, __builtin_is_structural(T)>;
template <class T> using Complete = IC<bool, __is_complete_type(T)>;
template <class T> struct CtorBase : IC<bool, __is_constructible(T, int)> {};
template <class T> constexpr bool ntctor_v = __is_nothrow_constructible(T);
template <class T> using ReadNtV = IC<bool, ntctor_v<T>>;
template <class T> using NdA = IC<bool, __is_constructible(Plain, int) && sizeof(T) != 0>;

// 1. Complete (`unaccounted=0`): each family on non-template and clean
//    specialized classes, access, deletion, computed specifications that
//    read only keyed parts, and a `_v` variable.
using c1 = Ctor<Plain, int>;
using c2 = Ctor<CleanBox<int>, int>;
using c3 = NtCtor<Plain, int>;
using c4 = NtCtor<CleanBox<int>, const CleanBox<int> &>;
using c5 = Asg<Plain &, const Plain &>;
using c6 = Conv<int, Plain>;
using c7 = Inv<void (*)(Plain), int>;
using c8 = Empty<Plain>;
using c9 = Final<CleanBox<int>>;
using c10 = TrivCopy<CleanBox<int>>;
using c11 = NtDtor<CleanBox<int>>;
using c12 = PolyT<Poly<int>>;
using c13 = BaseOf<CleanBox<int>, Derived<int>>;
using c14 = Ctor<Priv, int>;
using c15 = Ctor<PrivT<int>, int>;
using c16 = Ctor<Del, int>;
using c17 = Ctor<DelT<int>, int>;
using c18 = NtCtor0<NsdmiClean<int>>;
using c19 = NtCtor0<UsesEqC>;
using c20 = NtCtor<IDc<int>, int>;
using c21 = ReadNtV<NsdmiClean<long>>;
constexpr bool c22 = CtorBase<Plain>::value;
constexpr bool c23 = CtorBase<CleanBox<int>>::value;

// 2. Charged (`unaccounted=1`): unkeyed noexcept-dependent member,
//    conversion, default member initializer (dependent and fixed), base
//    destructor, defaulted `==`, inheriting constructor; T3 traits; a `_v`
//    variable; a non-dependent trait of the pattern (evaluated outside the
//    key).
using x1 = NtCtor0<NoexMem<int>>;
using x2 = NtConv<ConvOp<int>, int>;
using x3 = NtCtor0<Nsdmi<int>>;
using x4 = NtCtor0<NsdmiFixed<int>>;
using x5 = NtDtor<DDtor<int>>;
using x6 = NtCtor0<UsesEqD>;
using x7 = NtCtor<ID<int>, int>;
using x8 = Struct<CleanBox<int>>;
using x9 = Complete<CleanBox<int>>;
using x10 = ReadNtV<Nsdmi<long>>;
using x11 = NdA<int>;

// 3. First use, then reuse: T2 and T1, charged and clean.
using r1 = Ctor<Unk<int>, int>;
using r2 = Ctor2<Unk<int>, int>;
using r3 = Ctor<CleanBox<long>, long>;
using r4 = Ctor2<CleanBox<long>, long>;
using r5 = Empty<Unk<long>>;
using r6 = Empty2<Unk<long>>;
using r7 = Empty<CleanBox<short>>;
using r8 = Empty2<CleanBox<short>>;

// 4. Lazy member extents (M3), charged on first use and on reuse: an
//    implicit default constructor's declaration, an inheriting
//    constructor's declaration, an out-of-line defaulted `==`'s
//    deletedness, and computed exception specifications (implicit
//    constructor, defaulted `==`, inheriting constructor, implicit
//    destructor) first computed outside any key.
using m1 = Ctor0<HasDM<int>>;
using m2 = Ctor0b<HasDM<int>>;
using m3 = Ctor<IDm<int>, int>;
using m4 = Ctor2<IDm<int>, int>;
using m5 = EqTriv<OL<int>>;
constexpr bool pre1 = noexcept(NoexMem<long>());
constexpr bool pre2 = noexcept(EqD<long>{} == EqD<long>{});
constexpr bool pre3 = noexcept(ID<long>(1));
constexpr bool pre4 = noexcept(Wrap<DDtor<long>>());
struct UsesEqD2 { UsesEqD2(bool = EqD<long>{} == EqD<long>{}); };
using m6 = NtCtor0<NoexMem<long>>;
using m7 = NtCtor0<UsesEqD2>;
using m8 = NtCtor<ID<long>, int>;
using m9 = NtDtor<Wrap<DDtor<long>>>;
