// The base-clause of an implicit instantiation is read member by member
// (spec/ast.md §18.14.11): when a dependent base-specifier's substitution
// reads a missed specialization, its `BaseClause` key charges, and every
// key that reads the choice charges, whether the class was first
// instantiated under the key (section 2) or before it (section 1). A reader
// of the class's completion reads the choice (rule B): a trait over the
// class or over a class derived from it, a derivation or conversion through
// the class's bases, a member class of a class template. A member found in
// the chosen base charges through the lookup (rule L), directly or by a
// default argument, which delegates to the `BaseClause` key. A member the
// class declares itself reads the class's definition, the base clause with it
// (`MemOwn`, WP-5834: charged, though the answer does not change). Section 3
// keeps the same shapes complete when the choice is fully keyed, the base is
// pure or non-dependent, or the key does not read the class (its identity
// only, or the base side of a derivation test). Section 4: a member typedef
// whose alias key misses is read by a conversion function through a static
// member (`C1`) or directly (`C2`), and both charge, whether the alias key is
// formed or reused (rule K). Section 5: overload resolution converts a
// pointer through the chosen base. Section 6: the other readers of the
// completion, in three orders, through derived, partially specialized,
// member and non-template classes, and argument-dependent lookup. Section 7:
// a reader of the completion in a template head. Section 8: a member's
// requires-clause naming the class's own member reads that definition
// (WP-5834), one converting the class through its chosen base too.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-class-template-bases.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
struct MB { static constexpr int v = 1; };
struct OB { static constexpr int v = 2; };
// `TrB<long>` reads an unkeyed `noexcept`; `TrBC` is its clean twin.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };

template <class T> using Cm = IC<bool, __is_convertible(T *, Meta *)>;
template <class T> using Cv = IC<bool, __is_convertible(T *, MB *)>;
template <class B, class T> using Base = IC<bool, __is_base_of(B, T)>;
template <class T> using Mv = IC<int, T::v>;
template <class T, int V = T::v> struct DefV { static constexpr int value = V; };
template <class T> using Ptr = T *;

// 1. Charged (`unaccounted=1`), the class instantiated first.
template <class T> struct S10 : TrB<T>::type {};
template <class T> struct S9 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct O { struct In : TrB<T>::type {}; };
template <class T> struct SV : Pick<noexcept(W<T>()), MB, OB>::type {};
constexpr int z10 = sizeof(S10<long>);
constexpr int z9 = sizeof(S9<long>);
constexpr int zo = sizeof(O<long>::In);
constexpr int zv = sizeof(SV<long>);
using a1 = Cm<S10<long>>;
using a2 = Cv<S9<long>>;
using a3 = Base<Meta, S10<long>>;
struct D10 : S10<long> {};
using a4 = Cm<D10>;
using a5 = Cm<O<long>::In>;
using a6 = Mv<SV<long>>;
using a7 = DefV<SV<long>>;

// 2. Charged, the class first instantiated under the key.
template <class T> struct S10b : TrB<T>::type {};
template <class T> struct S9b : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct Ob { struct In : TrB<T>::type {}; };
template <class T> struct SVb : Pick<noexcept(W<T>()), MB, OB>::type {};
using k1 = Cm<S10b<long>>;
using k2 = Cv<S9b<long>>;
using k3 = Cm<Ob<long>::In>;
using k4 = Mv<SVb<long>>;
using k5 = DefV<SVb<int>>;

// 3. Complete (`unaccounted=0`): the clean twins in both orders, a pure and
//    a non-dependent base, and keys that read a missed class's identity
//    only (a pointer to it, the base side of a derivation test).
template <class T> struct S10C : TrBC<T>::type {};
template <class T> struct S9C : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {};
template <class T> struct OC { struct In : TrBC<T>::type {}; };
template <class T> struct SVC : Pick<__is_same(T, long), MB, OB>::type {};
constexpr int zc10 = sizeof(S10C<long>);
constexpr int zc9 = sizeof(S9C<long>);
constexpr int zco = sizeof(OC<long>::In);
constexpr int zcv = sizeof(SVC<long>);
using c1 = Cm<S10C<long>>;
using c2 = Cv<S9C<long>>;
using c3 = Base<Meta, S10C<long>>;
struct D10C : S10C<long> {};
using c4 = Cm<D10C>;
using c5 = Cm<OC<long>::In>;
using c6 = Mv<SVC<long>>;
using c7 = DefV<SVC<long>>;
template <class T> struct S10Cb : TrBC<T>::type {};
template <class T> struct SVCb : Pick<__is_same(T, long), MB, OB>::type {};
using ck1 = Cm<S10Cb<long>>;
using ck2 = Mv<SVCb<long>>;
template <class T> struct PB : T {};
template <class T> struct NB : Meta {};
using cp1 = Cm<PB<Meta>>;
using cp2 = Cm<NB<long>>;
using ci1 = Ptr<S10<long>>;
using ci2 = IC<bool, __is_convertible(Meta *, S10<long> *)>;
// A member declared in the class itself: the key reads the class's definition,
// which has the missed choice (WP-5834): charged, in both orders.
template <class T> using MemOwn = typename T::own;
template <class T> struct S8 : TrB<T>::type { using own = int; };
constexpr int z8 = sizeof(S8<long>);
using co1 = MemOwn<S8<long>>;
template <class T> struct S8b : TrB<T>::type { using own = int; };
using co2 = MemOwn<S8b<long>>;

// 4. A member typedef whose evaluation an alias key holds (`NoexW<T>`
//    charged), read by the class through a static member's initializer
//    (C1) or directly (C2): the typedef's member extent reads the charged
//    key, so the class misses and a trait over it charges. `C1` forms each
//    `NoexW` key; `C2` reads it again (a repeat, or the alias cache).
//    Fails open (`unaccounted=0`) without the extent's read of the key.
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> using NoexW = Pick<noexcept(W<T>()), unsigned char, unsigned long>;
template <class C> struct C1 {
  typedef typename NoexW<C>::type size_type;
  static const unsigned long npos = static_cast<size_type>(-1);
  operator typename Pick<(npos > 255), Meta, Other>::type() const;
};
using c1i = Conv<C1<int>, Meta>;
using c1l = Conv<C1<long>, Meta>;
template <class C> struct C2 {
  typedef typename NoexW<C>::type size_type;
  operator typename Pick<(sizeof(size_type) > 1), Meta, Other>::type() const;
};
using c2i = Conv<C2<int>, Meta>;
using c2l = Conv<C2<long>, Meta>;

// 5. A derivation in overload resolution: `S10<long> *` and `D10 *` convert
//    to `Meta *` only through the chosen base (charged); the clean twin
//    stays complete.
Meta pick(Meta *);
Other pick(...);
template <class T> using Pk = decltype(pick((T *)0));
using d1 = Pk<S10<long>>;
using d2 = Pk<D10>;
using d3 = Pk<S10C<long>>;

// 6. Every reader of a class's completion reads its base-specifier choice
//    (rule B), with the class first instantiated under the key (`Bk`), by
//    `sizeof` before it (`Bi`) or by a member use before it (`Bm`): a
//    derived-to-base pointer conversion in overload resolution (`RPtr`),
//    `__is_base_of`, `__is_convertible` through an inherited conversion
//    function and to a base pointer, argument-dependent lookup through a
//    chosen base's hidden friend, with (`RAdl`) and without (`RAdt`) a
//    conversion, and an inherited conversion function in an implicit
//    conversion (`RIc`). The same through a class template derived from it
//    (`BDn`), a base chosen by a partial specialization (`BPs`), a member
//    class (`BOut<long>::In`) and a non-template derived class (`BDnt`). The
//    clean twins (`BCk`, `BCi`, `BPsC`) stay complete. A member the class
//    declares itself (`ROwn`) charges with the class's definition (WP-5834),
//    and so does a member found in the chosen base (`RV`).
namespace bm {
struct BMB {
  static constexpr int v = 1;
  operator Meta() const;
  friend Meta adlf(const BMB &);
  template <class U> friend Meta adlt(const U &) { return {}; }
};
} // namespace bm
namespace bo {
struct BOB {
  static constexpr int v = 2;
  friend Other adlf(const BOB &);
  template <class U> friend Other adlt(const U &) { return {}; }
};
} // namespace bo
template <class T> T &&dv();
Meta bpick(const bm::BMB *);
Other bpick(const void *);
Meta icf(Meta);
Other icf(...);
template <class X> using RPtr = decltype(bpick(static_cast<X *>(nullptr)));
template <class X> using RBo = IC<bool, __is_base_of(bm::BMB, X)>;
template <class X> using RCv = IC<bool, __is_convertible(X, Meta)>;
template <class X> using RCp = IC<bool, __is_convertible(X *, bm::BMB *)>;
template <class X> using RAdl = decltype(adlf(dv<X &>()));
template <class X> using RAdt = decltype(adlt(dv<X &>()));
template <class X> using RIc = decltype(icf(dv<X &>()));
template <class X> using ROwn = typename X::own;
template <class X> using RV = IC<int, X::v>;
template <class T> struct Bk : Pick<__is_same(typename TrB<T>::type, Meta), bm::BMB, bo::BOB>::type { using own = int; };
template <class T> struct Bi : Pick<__is_same(typename TrB<T>::type, Meta), bm::BMB, bo::BOB>::type { using own = int; };
template <class T> struct Bm : Pick<__is_same(typename TrB<T>::type, Meta), bm::BMB, bo::BOB>::type { using own = int; };
template <class T> struct BCk : Pick<__is_same(typename TrBC<T>::type, Meta), bm::BMB, bo::BOB>::type { using own = int; };
template <class T> struct BCi : Pick<__is_same(typename TrBC<T>::type, Meta), bm::BMB, bo::BOB>::type { using own = int; };
constexpr int zbi = sizeof(Bi<long>);
constexpr int zbci = sizeof(BCi<long>);
constexpr int zbm = Bm<long>::v;
template <class T> struct BDn : Bk<T> {};
template <class T, class = void> struct BSel { using type = bo::BOB; };
template <class T> struct BSel<T, typename Pick<__is_same(typename TrB<T>::type, Meta), void, int>::type> { using type = bm::BMB; };
template <class T> struct BPs : BSel<T>::type {};
template <class T, class = void> struct BSelC { using type = bo::BOB; };
template <class T> struct BSelC<T, typename Pick<__is_same(typename TrBC<T>::type, Meta), void, int>::type> { using type = bm::BMB; };
template <class T> struct BPsC : BSelC<T>::type {};
template <class T> struct BOut { struct In : Pick<__is_same(typename TrB<T>::type, Meta), bm::BMB, bo::BOB>::type {}; };
struct BDnt : Bi<long> {};
using bk1 = RPtr<Bk<long>>;
using bk2 = RBo<Bk<long>>;
using bk3 = RCv<Bk<long>>;
using bk4 = RCp<Bk<long>>;
using bk5 = RAdl<Bk<long>>;
using bk6 = RAdt<Bk<long>>;
using bk7 = RIc<Bk<long>>;
using bi1 = RPtr<Bi<long>>;
using bi2 = RBo<Bi<long>>;
using bi3 = RCv<Bi<long>>;
using bi4 = RCp<Bi<long>>;
using bi5 = RAdl<Bi<long>>;
using bi6 = RAdt<Bi<long>>;
using bi7 = RIc<Bi<long>>;
using bm1 = RPtr<Bm<long>>;
using bm2 = RBo<Bm<long>>;
using bm6 = RAdt<Bm<long>>;
using bd1 = RPtr<BDn<long>>;
using bd2 = RBo<BDn<long>>;
using bd6 = RAdt<BDn<long>>;
using bp1 = RPtr<BPs<long>>;
using bp2 = RBo<BPs<long>>;
using bp6 = RAdt<BPs<long>>;
using bo1 = RPtr<BOut<long>::In>;
using bo2 = RBo<BOut<long>::In>;
using bo6 = RAdt<BOut<long>::In>;
using bt1 = RPtr<BDnt>;
using bt2 = RBo<BDnt>;
using bt6 = RAdt<BDnt>;
using bv1 = RV<Bk<long>>;
using bv2 = RV<Bi<long>>;
using bc1 = RPtr<BCk<long>>;
using bc2 = RBo<BCk<long>>;
using bc3 = RCv<BCk<long>>;
using bc6 = RAdt<BCk<long>>;
using bc7 = RIc<BCi<long>>;
using bc8 = RPtr<BCi<long>>;
using bc9 = RAdt<BPsC<long>>;
using bw1 = ROwn<Bk<long>>;
using bw2 = ROwn<Bi<long>>;
using bw3 = ROwn<BCk<long>>;

// 7. A reader of the completion in a template head (a default template
//    argument converting through the chosen base) is the template's: it
//    charges the keys that use the class template (`UHdP`), function
//    template (`UHdF`) or alias template (`UHdA`, through its delegation
//    and the alias template's declaration extent) with that default; the
//    clean twins stay complete.
template <class U, class R = decltype(pick((S10<long> *)0))> struct HdP { using type = R; };
template <class U, class R = decltype(pick((S10C<long> *)0))> struct HdPc { using type = R; };
template <class U, class R = decltype(pick((S10<long> *)0))> R hdf();
template <class U, class R = decltype(pick((S10C<long> *)0))> R hdfc();
template <class U, class R = decltype(pick((S10<long> *)0))> using HdA = R;
template <class U, class R = decltype(pick((S10C<long> *)0))> using HdAc = R;
template <class X> using UHdP = typename HdP<X>::type;
template <class X> using UHdPc = typename HdPc<X>::type;
template <class X> using UHdF = decltype(hdf<X>());
template <class X> using UHdFc = decltype(hdfc<X>());
template <class X> using UHdA = HdA<X>;
template <class X> using UHdAc = HdAc<X>;
using hd1 = UHdP<char>;
using hd2 = UHdPc<char>;
using hd3 = UHdF<char>;
using hd4 = UHdFc<char>;
using hd5 = UHdA<char>;
using hd6 = UHdAc<char>;

// 8. A requires-clause naming a member the class declares (WP-5834: charged): a
//    defaulted special member's (`VK`, `VD`), checked when the class's
//    special members are selected at its `}`, and a member function's
//    checked when a call or a member access finds it (`VF`, `VH`) map the
//    member to the class's own; the key reads the class's definition. Both
//    orders: `VI` is instantiated before its key.
template <class T> constexpr bool dc = __is_constructible(T);
template <class T> T &&vdv();
template <class X> using RO = typename X::own;
template <class X> using RG = decltype(vdv<X>().g());
template <class X> using RH = decltype(X::h());
template <class T> struct VK : TrB<T>::type { using own = T; VK() requires dc<own> = default; };
template <class T> struct VI : TrB<T>::type { using own = T; VI() requires dc<own> = default; };
template <class T> struct VT : TrB<T>::type { using own = T; VT() requires dc<T> = default; };
template <class T> struct VF : TrB<T>::type { using own = T; int g() requires dc<own>; };
template <class T> struct VH : TrB<T>::type { using own = T; static int h() requires dc<own>; };
template <class T> struct VD : TrB<T>::type { using own = T; ~VD() requires dc<own> = default; };
constexpr int zi = sizeof(VI<long>);
using vo1 = RO<VK<long>>;
using vo2 = RO<VI<long>>;
using vo3 = RO<VT<long>>;
using vo4 = RO<VF<long>>;
using vo5 = RO<VD<long>>;
using vg1 = RG<VF<long>>;
using vh1 = RH<VH<long>>;
// A requires-clause that converts the class through its chosen base reads
// the choice when the special members are selected at its `}`: the
// constructor's or destructor's constraint key charges (`VC2`, `VD2`, and
// `VC3` instantiated before its key), and so do the traits whose value flips
// with it (`DC`, `DD`). The class's own extent read that key, so a later
// lookup of its own member charges too (`RO<VC2<long>>`), conservatively.
template <class T> struct VC2 : TrB<T>::type {
  using own = T;
  VC2() requires dc<own> && __is_convertible(VC2 *, Meta *) = default;
};
template <class T> struct VC3 : TrB<T>::type {
  using own = T;
  VC3() requires dc<own> && __is_convertible(VC3 *, Meta *) = default;
};
template <class T> struct VD2 : TrB<T>::type {
  using own = T;
  ~VD2() requires dc<own> && __is_convertible(VD2 *, Meta *) = default;
  ~VD2() = delete;
};
template <class X> using DC = IC<bool, __is_constructible(X)>;
template <class X> using DD = IC<bool, __is_destructible(X)>;
constexpr int zc3 = sizeof(VC3<long>);
using vc1 = RO<VC2<long>>;
using vc2 = DC<VC2<long>>;
using vc3 = RO<VC3<long>>;
using vc4 = DC<VC3<long>>;
using vd1 = RO<VD2<long>>;
using vd2 = DD<VD2<long>>;
