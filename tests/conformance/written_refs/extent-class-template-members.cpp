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
