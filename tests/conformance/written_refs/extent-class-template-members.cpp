// Members of class template instantiations (spec/ast.md §18.14.11): each
// member declaration of a class being instantiated is an extent of its own
// inside the class's, and so is each member-declaration of a class in a
// dependent context (a class template's or partial specialization's
// definition, a member class template's), whose declaration extent opens
// at its head as a non-template class's does.
// - A member alias template keeps a bit of its own: its key charges when
//   the substitution of the class's arguments into its declaration, its
//   pattern's declaration at the template's definition, or a sibling member
//   it names whose own declaration missed, read a missed specialization; a
//   sibling's miss that it does not read leaves it complete (section 3).
// - A read the definition makes non-dependently (a member typedef, a static
//   member's type or value, a member function's return type, a field, a
//   conversion function, a base class, an enumerator, a nested class or
//   member class template, a partial specialization's members) puts the
//   pattern in `extent_miss`, and every class instantiated from it inherits
//   the miss. A member class template of a non-template class is such a
//   pattern: `MT::In<int>` charges, while a miss of a sibling of `In` in
//   `MT` does not reach it.
// - A class member lookup that goes on into a class's bases reads that
//   class's base-specifier choice: a choice that read a missed specialization
//   charges the innermost key and every open member (sections 4 and 5, every
//   lookup form). A name found in the class or a nearer class, a
//   non-dependent or pure base and a fully keyed choice charge nothing.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-class-template-members.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
// `TrB<long>` reads an unkeyed `noexcept` (`extent_miss`); `TrBC` is clean.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> T &&dv();
template <class T> using MemT = typename T::type;
template <class T> using SV = decltype(T::v);
template <class T> using Ret = decltype(dv<T &>().f());
template <class T> using FT = decltype(dv<T &>().x);
template <class T> using MemTy = decltype(T::m);
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> using EV = IC<int, T::e>;
template <class T> using BV = IC<bool, T::b>;
template <class T> using MAT = typename T::template mty<int>;
template <class T> using InT = typename T::template In<int>::type;

// 1. Instantiation: a member alias template's own reads and the siblings it
//    names (an alias template, a typedef, a typedef chain, a static data
//    member, a static member function, an enumerator, a member of the
//    enclosing class template).
template <class T> struct A1 { template <class U> using mty = typename TrB<T>::type; };
using a1 = A1<long>::mty<int>;
using a2 = MAT<A1<long>>;
template <class T> struct A3 {
  template <class V> using bad = typename TrB<T>::type;
  template <class U> using rd = bad<U>;
};
using a3 = A3<long>::rd<int>;
template <class T> struct A4 {
  using bad = typename TrB<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
};
using a4 = A4<long>::rd<char>;
template <class T> struct A5 {
  using bad = typename TrB<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, typename A5::bad, int>;
};
using a5 = A5<long>::rd<char>;
template <class T> struct A6 {
  using bad = typename TrB<T>::type;
  using mid = bad;
  template <class U> using rd = Pick<sizeof(U) == 1, mid, int>;
};
using a6 = A6<long>::rd<char>;
template <class T> struct A7 {
  static typename TrB<T>::type v;
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(v), int>;
};
using a7 = A7<long>::rd<char>;
template <class T> struct A8 {
  static typename TrB<T>::type f();
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(f()), int>;
};
using a8 = A8<long>::rd<char>;
template <class T> struct A9 {
  enum { e = __is_same(typename TrB<T>::type, Meta) ? 1 : 2 };
  template <class U> using rd = Pick<sizeof(U) == 1, IC<int, e>, int>;
};
using a9 = A9<long>::rd<char>;
template <class T> struct A10 {
  using bad = typename TrB<T>::type;
  template <class V> struct In { template <class U> using rd = Pick<sizeof(U) == 1, bad, int>; };
};
using a10 = A10<long>::In<int>::rd<char>;

// 2. Definition: what a class template's definition reads non-dependently.
template <class T> struct B1 { template <class U> using mty = TrB<long>::type; };
using b1 = B1<int>::mty<int>;
using b2 = MAT<B1<int>>;
template <class T> struct B3 { using type = TrB<long>::type; };
using b3 = MemT<B3<int>>;
template <class T> struct B4 { static TrB<long>::type v; };
using b4 = SV<B4<int>>;
template <class T> struct B5 { TrB<long>::type f() const; };
using b5 = Ret<B5<int>>;
template <class T> struct B6 { TrB<long>::type x; };
using b6 = FT<B6<int>>;
template <class T> struct B7 { operator TrB<long>::type() const; };
using b7 = Conv<B7<int>, Meta>;
template <class T> struct B8 : TrB<long>::type {};
using b8 = Conv<B8<int> *, Meta *>;
template <class T> struct B9 { enum { e = __is_same(TrB<long>::type, Meta) ? 1 : 2 }; };
using b9 = EV<B9<int>>;
template <class T> struct B10 { static constexpr bool b = __is_same(TrB<long>::type, Meta); };
using b10 = BV<B10<int>>;
template <class T> struct B11 { struct In { using type = TrB<long>::type; }; };
using b11 = MemT<typename B11<int>::In>;
template <class T> struct B12 { template <class U> struct In { using type = TrB<long>::type; }; };
using b12 = MemT<typename B12<int>::template In<int>>;
template <class T, class U> struct BP { using type = int; };
template <class T> struct BP<T, int> { using type = TrB<long>::type; };
using b13 = MemT<BP<char, int>>;
template <class T> struct BP<T, char> { template <class U> using mty = TrB<long>::type; };
using b14 = BP<int, char>::mty<int>;
template <class T> struct B15 {
  using bad = TrB<long>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
};
using b15 = B15<int>::rd<char>;
template <class T> struct B16 {
  template <class V> using bad = TrB<long>::type;
  template <class U> using rd = bad<U>;
};
using b16 = B16<int>::rd<int>;
template <class T> struct B17 {
  struct In { using type = TrB<long>::type; };
  template <class U> using rd = Pick<sizeof(U) == 1, typename In::type, int>;
};
using b17 = B17<int>::rd<char>;
// A member class template of a non-template class.
struct MT { template <class U> struct In { using type = TrB<long>::type; }; };
using m1 = InT<MT>;
using m2 = MemT<MT::In<int>>;
struct MT2 { template <class U> struct In { TrB<long>::type m; }; };
using m3 = MemTy<MT2::In<int>>;

// 3. Complete: a member alias template that does not read a sibling's miss
//    (at the instantiation or at the definition), a member class template
//    whose enclosing class's sibling misses, and the clean twins.
template <class T> struct O1 {
  using bad = typename TrB<T>::type;
  using fine = int;
  template <class U> using ok = Pick<sizeof(U) == 1, fine, int>;
};
using o1 = O1<long>::ok<char>;
template <class T> struct O2 {
  using bad = TrB<long>::type;
  using fine = int;
  template <class U> using ok = Pick<sizeof(U) == 1, fine, int>;
};
using o2 = O2<int>::ok<char>;
template <class T> struct O3 {
  template <class V> using bad = TrB<long>::type;
  template <class U> using ok = Pick<sizeof(U) == 1, U, int>;
};
using o3 = O3<int>::ok<char>;
struct O4 {
  using bad = TrB<long>::type;
  template <class U> struct In { using type = int; };
};
using o4 = MemT<O4::In<int>>;
template <class T> struct O5 {
  static typename TrB<T>::type f();
  static int g();
  template <class U> using ok = Pick<sizeof(U) == 1, decltype(g()), int>;
};
using o5 = O5<long>::ok<char>;
template <class T> struct C1 { template <class U> using mty = typename TrBC<T>::type; };
using c1 = C1<long>::mty<int>;
template <class T> struct C4 {
  using bad = typename TrBC<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
};
using c4 = C4<long>::rd<char>;
template <class T> struct CB1 { template <class U> using mty = TrBC<long>::type; };
using cb1 = CB1<int>::mty<int>;
template <class T> struct CB3 { using type = TrBC<long>::type; };
using cb3 = MemT<CB3<int>>;
template <class T> struct CB7 { operator TrBC<long>::type() const; };
using cb7 = Conv<CB7<int>, Meta>;
template <class T> struct CB15 {
  using bad = TrBC<long>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
};
using cb15 = CB15<int>::rd<char>;
struct MTC { template <class U> struct In { using type = TrBC<long>::type; }; };
using cm2 = MemT<MTC::In<int>>;
struct MT2C { template <class U> struct In { TrBC<long>::type m; }; };
using cm3 = MemTy<MT2C::In<int>>;

// 4. Base set: a member that looks a name up in its class and finds it in a
//    base chosen by a base-specifier that read a missed specialization (a
//    type, a static member's value, a member alias template; through a base
//    whose own base-specifier missed; a member typedef read by a later
//    sibling), and, complete, the clean twins (a fully keyed choice), a
//    lookup in the class, a sibling that does not look into the base, a
//    non-dependent and a pure base. `GHid5` reads the definition (WP-5834).
struct MB { using type = Meta; static constexpr int v = 1; template <class U> using t = Meta; };
struct OB { using type = Other; static constexpr int v = 2; template <class U> using t = Other; };
template <class T> struct S5 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename S5::type, int>;
};
using s5 = S5<long>::rd<char>;
template <class T> struct S6 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<int, S6::v>, int>;
};
using s6 = S6<long>::rd<char>;
template <class T> struct S7 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = typename S7::template t<U>;
};
using s7 = S7<long>::rd<char>;
template <class T> struct Mid : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct S11 : Mid<T> {
  template <class U> using rd = Pick<sizeof(U) == 1, typename S11::type, int>;
};
using s11 = S11<long>::rd<char>;
template <class T> struct S12 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  using mine = typename S12::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using s12 = S12<long>::rd<char>;
template <class T> struct S8 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  using own = int;
  template <class U> using rd = Pick<sizeof(U) == 1, typename S8::own, int>;
  template <class U> using ok = Pick<sizeof(U) == 1, U, int>;
  template <class U> using inh = typename S8::type;
};
using s8 = S8<long>::rd<char>;
using s8b = S8<long>::ok<char>;
using s8c = S8<long>::inh<char>;
template <class T> struct S9 : MB {
  template <class U> using rd = Pick<sizeof(U) == 1, typename S9::type, int>;
};
using s9 = S9<long>::rd<char>;
template <class T> struct Id : MB {};
template <class T> struct S10 : Id<T> {
  template <class U> using rd = Pick<sizeof(U) == 1, typename S10::type, int>;
};
using s10 = S10<long>::rd<char>;
template <class T> struct SC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename SC5::type, int>;
};
using sc5 = SC5<long>::rd<char>;
template <class T> struct SC6 : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<int, SC6::v>, int>;
};
using sc6 = SC6<long>::rd<char>;
template <class T> struct SC7 : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = typename SC7::template t<U>;
};
using sc7 = SC7<long>::rd<char>;
template <class T> struct MidC : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {};
template <class T> struct SC11 : MidC<T> {
  template <class U> using rd = Pick<sizeof(U) == 1, typename SC11::type, int>;
};
using sc11 = SC11<long>::rd<char>;

// 5. Every lookup form reads the choice (the read is in class member lookup
//    itself): a helper alias substituted inside a member (`MemT`, `GetV`), a
//    member access (`.m`, `.f()`), a namespace-scope alias, an unqualified
//    name in class scope (a class template and a non-template class over a
//    specialization whose choice missed) and a failed lookup in a partial
//    specialization's match charge. Complete: each twin over a fully keyed
//    choice, and a name found in a nearer class that hides the chosen base.
struct MB5 { using type = Meta; static constexpr int v = 1; static Meta f(); Meta m; };
struct OB5 { using type = Other; static constexpr int v = 2; static Other f(); Other m; };
struct MZ5 { static constexpr int z = 1; };
template <class X> using GetV = IC<int, X::v>;
template <class X> using GetTT = typename X::t;
template <class X, class = void> struct HasZ { static constexpr int value = 2; };
template <class X> struct HasZ<X, decltype(void(X::z))> { static constexpr int value = 1; };
template <class T> struct GB5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, MemT<GB5>, int>;
};
using gb5 = GB5<long>::rd<char>;
template <class T> struct GL5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {
  template <class U> using rd = GetV<GL5>;
};
using gl5 = GL5<long>::rd<char>;
template <class T> struct GC5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {
  template <class U>
  using rd = Pick<sizeof(U) == 1, decltype(dv<typename Pick<sizeof(U) != 0, GC5, int>::type &>().m), int>;
};
using gc5 = GC5<long>::rd<char>;
template <class T> struct GF5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {
  template <class U>
  using rd = Pick<sizeof(U) == 1, decltype(dv<typename Pick<sizeof(U) != 0, GF5, int>::type &>().f()), int>;
};
using gf5 = GF5<long>::rd<char>;
template <class T> struct GN5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {};
using gn5 = MemT<GN5<long>>;
template <class T> struct GQ5 : GN5<long> {
  template <class U> using rd = Pick<sizeof(U) == 1, type, int>;
};
using gq5 = GQ5<int>::rd<char>;
struct GU5 : GN5<long> { using t = type; };
using gu5 = GetTT<GU5>;
template <class T> struct GZ5 : Pick<__is_same(typename TrB<T>::type, Meta), MZ5, OB5>::type {};
constexpr int gz5 = HasZ<GZ5<long>>::value;
template <class T> struct GBC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB5, OB5>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, MemT<GBC5>, int>;
};
using gbc5 = GBC5<long>::rd<char>;
template <class T> struct GLC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB5, OB5>::type {
  template <class U> using rd = GetV<GLC5>;
};
using glc5 = GLC5<long>::rd<char>;
template <class T> struct GCC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB5, OB5>::type {
  template <class U>
  using rd = Pick<sizeof(U) == 1, decltype(dv<typename Pick<sizeof(U) != 0, GCC5, int>::type &>().m), int>;
};
using gcc5 = GCC5<long>::rd<char>;
template <class T> struct GFC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB5, OB5>::type {
  template <class U>
  using rd = Pick<sizeof(U) == 1, decltype(dv<typename Pick<sizeof(U) != 0, GFC5, int>::type &>().f()), int>;
};
using gfc5 = GFC5<long>::rd<char>;
template <class T> struct GNC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB5, OB5>::type {};
using gnc5 = MemT<GNC5<long>>;
template <class T> struct GQC5 : GNC5<long> {
  template <class U> using rd = Pick<sizeof(U) == 1, type, int>;
};
using gqc5 = GQC5<int>::rd<char>;
struct GUC5 : GNC5<long> { using t = type; };
using guc5 = GetTT<GUC5>;
template <class T> struct GZC5 : Pick<__is_same(typename TrBC<T>::type, Meta), OB5, MZ5>::type {};
constexpr int gzc5 = HasZ<GZC5<long>>::value;
template <class T> struct GHidMid5 : Pick<__is_same(typename TrB<T>::type, Meta), MB5, OB5>::type {
  using type = int;
};
template <class T> struct GHid5 : GHidMid5<T> {};
using ghid5 = MemT<GHid5<long>>;
