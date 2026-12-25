// Holder totality (spec/ast.md §18.14.11): every read made while a holder is
// open (a key, a class extent, a member extent, a pattern member extent, a
// function or variable declaration extent, a deduced-default attempt) ends as
// an edge a consumer follows, a charge on that holder, or a proved exemption.
// - Rule L: every class-scope search that goes on into a class's bases reads
//   that class's base-specifier choice, found or not (section 1); no key kind
//   is excused, only a recorded edge to the class's base-clause key is
//   (section 2).
// - Rule K: a key committed, reused or answered by a cache while an extent is
//   the innermost holder charges that extent unless it is certified; a
//   verdict not final yet is resolved when the extent ends (section 3). A
//   deduction that succeeds hands what it relied on to the holder that ran
//   it.
// - Rule M: a member lookup reads the found member's own bit; a member
//   typedef's miss is the member's, not the class's (section 4).
// - Rule P: a key reads the definition-time bit of the pattern it
//   substitutes when it opens (section 5).
// - Rule B: a reader of a class's completion reads its base-specifier
//   choice (section 6). Section 7: a namespace-scope template's head read.
// - Head reads: rule L/M reads in a defining head are the pattern's (section 9).
// The tests read the consumer verdict (`cert=` in the dump): a flip shape is
// not certified in either world, its clean twin is.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-holder-totality.refs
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

// Holder totality for class members (written-reference keys). Every read made
// while a holder is open (a key, a class extent, a member extent, a pattern
// member extent, a function or variable declaration extent) ends as an edge a
// consumer follows, a charge on that holder, or a proved exemption: never as
// nothing. Each flip shape reads a missed specialization along one path, so
// its value follows `W`'s `noexcept` (Meta in the `long` world, Other in the
// `int` world); each clean twin has the same structure over a fully keyed,
// pure or complete choice and keeps its value in both worlds.

// Shared pieces. `SN` chooses its base through a missed read; `SNC` through a
// pure one. `TA` is an alias key over the missed read; `TAC` is complete.
struct MB {
  using type = Meta;
  static constexpr int v = 1;
  static constexpr bool value = true;
  operator Meta() const;
  friend Meta adlf(const MB &);
};
struct OB {
  using type = Other;
  static constexpr int v = 2;
  friend Other adlf(const OB &);
};
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type { using own = int; };
template <class T> struct SNC : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type { using own = int; };
template <class T> using TA = typename TrB<T>::type;
template <class T> using TAC = typename TrBC<T>::type;
template <class X> using GetMine = typename X::mine;
template <bool B> struct EnIf {};
template <> struct EnIf<true> { using type = void; };

// 1. Rule L, lookup totality: every class-scope search step that leaves a
//    class for its bases reads that class's base-specifier choice, whether
//    the name is found or not, qualified or not.

// 1a. A failed unqualified class-scope lookup through a chosen base: the
//     name comes from the base in one world and from namespace scope in the
//     other (a member alias template, a helper alias over a member typedef,
//     a non-template class).
struct MQ { using qv = Meta; };
struct OQ {};
using qv = Other;
template <class T> struct NQ : Pick<__is_same(typename TrB<T>::type, Meta), MQ, OQ>::type {};
template <class T> struct TQ : NQ<long> {
  using mq = qv;
  template <class U> using rd = Pick<sizeof(U) == 1, qv, int>;
};
template <class X> using GetMq = typename X::mq;
struct N1 : NQ<long> {
  template <class U> using rd = Pick<sizeof(U) == 1, qv, int>;
};
using f8a = TQ<int>::rd<char>;
using f8b = GetMq<TQ<int>>;
using f8c = N1::rd<char>;
template <class T> struct NQC : Pick<__is_same(typename TrBC<T>::type, Meta), MQ, OQ>::type {};
template <class T> struct TQC : NQC<long> {
  using mq = qv;
  template <class U> using rd = Pick<sizeof(U) == 1, qv, int>;
};
struct N1C : NQC<long> {
  template <class U> using rd = Pick<sizeof(U) == 1, qv, int>;
};
using f8ac = TQC<int>::rd<char>;
using f8bc = GetMq<TQC<int>>;
using f8cc = N1C::rd<char>;

// 1b. A qualified lookup that finds the name through a chosen base inside a
//     partial specialization's match and inside a concept, both under a
//     member's extent.
struct MZ { static constexpr int z = 1; };
struct OZ {};
template <class T> struct NZ : Pick<__is_same(typename TrB<T>::type, Meta), MZ, OZ>::type {};
template <class T> struct NZC : Pick<__is_same(typename TrBC<T>::type, Meta), MZ, OZ>::type {};
template <class X, class = void> struct HasQ { static constexpr int value = 2; };
template <class X> struct HasQ<X, decltype(void(X::z))> { static constexpr int value = 1; };
template <class X> concept HasZc = requires { X::z; };
template <class T> struct SFq {
  using mine = IC<int, HasQ<NZ<T>>::value>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SFr {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<bool, HasZc<NZ<T>>>, int>;
};
using fqa = SFq<long>::rd<char>;
using fqb = GetMine<SFq<long>>;
using fqc = SFr<long>::rd<char>;
template <class T> struct SFqC {
  using mine = IC<int, HasQ<NZC<T>>::value>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SFrC {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<bool, HasZc<NZC<T>>>, int>;
};
using fqac = SFqC<long>::rd<char>;
using fqbc = GetMine<SFqC<long>>;
using fqcc = SFrC<long>::rd<char>;

// 1c. A base chosen through an alias key that is itself incomplete: the
//     base-clause key records a delegation to the alias key, and the choice
//     is missed because that delegation is not certified.
template <class T> struct SQ : Pick<__is_same(TA<T>, Meta), MB, OB>::type {};
template <class X> using GetQ = typename X::type;
template <class T> struct SG1 : Pick<__is_same(TA<T>, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename SG1::type, int>;
};
using g1a = GetQ<SQ<long>>;
using g1b = SG1<long>::rd<char>;
template <class T> struct SQC : Pick<__is_same(TAC<T>, Meta), MB, OB>::type {};
template <class T> struct SG1C : Pick<__is_same(TAC<T>, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename SG1C::type, int>;
};
using g1ac = GetQ<SQC<long>>;
using g1bc = SG1C<long>::rd<char>;

// 1d. A using-declaration that names a member of the chosen base, then a
//     value read of the redeclared name in a member.
template <class T> struct SH3 : SN<T> {
  using SN<T>::v;
  template <class U> using rd = Pick<v == 1 && sizeof(U) == 1, Meta, Other>;
};
using h1a = SH3<long>::rd<char>;
template <class T> struct SH3C : SNC<T> {
  using SNC<T>::v;
  template <class U> using rd = Pick<v == 1 && sizeof(U) == 1, Meta, Other>;
};
using h1ac = SH3C<long>::rd<char>;

// 2. No exemption by key kind: whether a key is excused from a base-choice
//    charge is decided by an edge it recorded, never by its kind.

// 2a. A base-clause key that runs a deduction: the base is the return type
//     of an overload chosen by SFINAE on `B::value`, which the chosen base of
//     `B` supplies in one world only.
template <class B> auto and_fn(int) -> IC<bool, B::value>;
template <class B> IC<bool, false> and_fn(...);
template <class B> struct And : decltype(and_fn<B>(0)) {};
template <class X> using AV = IC<bool, And<X>::value>;
template <class T> struct SA {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<bool, And<SN<T>>::value>, int>;
};
using f9ea = AV<SN<long>>;
using f9eb = SA<long>::rd<char>;
using f9eac = AV<SNC<long>>;
template <class T> struct SAC {
  template <class U> using rd = Pick<sizeof(U) == 1, IC<bool, And<SNC<T>>::value>, int>;
};
using f9ebc = SAC<long>::rd<char>;

// 2b. A default template argument, a partial specialization's match and a
//     concept that read a member through the chosen base (rejected through
//     the recorded edge to the base-clause key).
template <class X, bool = (X::v == 1)> struct IsOne { using type = Other; };
template <class X> struct IsOne<X, true> { using type = Meta; };
template <class X> using IO = typename IsOne<X>::type;
template <class T> struct SN3 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct SX2 {
  template <class U>
  using rd = Pick<sizeof(U) == 1, typename IsOne<typename Pick<sizeof(U) != 0, SN3<T>, int>::type>::type, int>;
};
template <class X, class = void> struct POne { using type = Other; };
template <class X> struct POne<X, typename EnIf<X::v == 1>::type> { using type = Meta; };
template <class X> using PO = typename POne<X>::type;
template <class X> concept COne = X::v == 1;
template <class X> using CO = IC<bool, COne<X>>;
using f9a = IO<SN<long>>;
using f9b = SX2<long>::rd<char>;
using f9c1 = PO<SN<long>>;
using f9c2 = CO<SN<long>>;
template <class T> struct SN3C : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {};
template <class T> struct SX2C {
  template <class U>
  using rd = Pick<sizeof(U) == 1, typename IsOne<typename Pick<sizeof(U) != 0, SN3C<T>, int>::type>::type, int>;
};
using f9ac = IO<SNC<long>>;
using f9bc = SX2C<long>::rd<char>;
using f9c1c = PO<SNC<long>>;
using f9c2c = CO<SNC<long>>;

// 3. Rule K, key conservation: a key committed or reused while an extent is
//    the innermost holder charges that extent unless the key is certified.

// 3a. An alias key under a member extent, three forms: read directly by a
//     member alias template, read by a member typedef that a member alias
//     template names, and the typedef read through a helper alias.
template <class T> struct SU11 {
  template <class U> using rd = Pick<sizeof(U) == 1, TA<T>, int>;
};
template <class T> struct SU9 {
  using mine = TA<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using su11 = SU11<long>::rd<char>;
using su9 = SU9<long>::rd<char>;
using su9b = GetMine<SU9<long>>;
template <class T> struct SU11C {
  template <class U> using rd = Pick<sizeof(U) == 1, TAC<T>, int>;
};
template <class T> struct SU9C {
  using mine = TAC<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using su11c = SU11C<long>::rd<char>;
using su9c = SU9C<long>::rd<char>;
using su9bc = GetMine<SU9C<long>>;

// 3b. The same in a non-template class, and at the definition of a class
//     template (a non-dependent alias key).
struct NC {
  using mine = TA<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using nc = NC::rd<char>;
using ncb = GetMine<NC>;
template <class T> struct SE1 {
  using mine = TA<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SE2 {
  template <class U> using rd = Pick<sizeof(U) == 1, TA<long>, int>;
};
using e1a = SE1<int>::rd<char>;
using e1b = GetMine<SE1<int>>;
using e1c = SE2<int>::rd<char>;
struct NCC {
  using mine = TAC<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using ncc = NCC::rd<char>;
using ncbc = GetMine<NCC>;
template <class T> struct SE1C {
  using mine = TAC<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SE2C {
  template <class U> using rd = Pick<sizeof(U) == 1, TAC<long>, int>;
};
using e1ac = SE1C<int>::rd<char>;
using e1bc = GetMine<SE1C<int>>;
using e1cc = SE2C<int>::rd<char>;

// 3c. A member typedef through a default template argument key (its value,
//     and the specialization's identity only).
template <class X, class D = TA<X>> struct DefA { using type = D; };
template <class X, class D = TA<X>> struct DefB {};
template <class T> struct SB2 {
  using mine = typename DefA<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SB2b {
  using mine = DefB<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b2a = SB2<long>::rd<char>;
using b2b = GetMine<SB2<long>>;
using b2ba = SB2b<long>::rd<char>;
using b2bb = GetMine<SB2b<long>>;
template <class X, class D = TAC<X>> struct DefAC { using type = D; };
template <class X, class D = TAC<X>> struct DefBC {};
template <class T> struct SB2C {
  using mine = typename DefAC<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SB2bC {
  using mine = DefBC<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b2ac = SB2C<long>::rd<char>;
using b2bc = GetMine<SB2C<long>>;
using b2bac = SB2bC<long>::rd<char>;
using b2bbc = GetMine<SB2bC<long>>;

// 3d. A member typedef through a non-type template parameter's type.
template <class X, TA<X> *P> struct NTy { using type = decltype(P); };
template <class T> struct SB3 {
  using mine = typename NTy<T, nullptr>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b3a = SB3<long>::rd<char>;
using b3b = GetMine<SB3<long>>;
template <class X, TAC<X> *P> struct NTyC { using type = decltype(P); };
template <class T> struct SB3C {
  using mine = typename NTyC<T, nullptr>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b3ac = SB3C<long>::rd<char>;
using b3bc = GetMine<SB3C<long>>;

// 3e. A concept-id, and a constrained partial specialization.
template <class X> concept IsM = __is_same(TA<X>, Meta);
template <class X> struct CP { using type = Other; };
template <class X> requires IsM<X> struct CP<X> { using type = Meta; };
template <class T> struct SB4 {
  using mine = IC<bool, IsM<T>>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SB4b {
  using mine = typename CP<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b4a = SB4<long>::rd<char>;
using b4b = GetMine<SB4<long>>;
using b4ba = SB4b<long>::rd<char>;
using b4bb = GetMine<SB4b<long>>;
template <class X> concept IsMC = __is_same(TAC<X>, Meta);
template <class X> struct CPC { using type = Other; };
template <class X> requires IsMC<X> struct CPC<X> { using type = Meta; };
template <class T> struct SB4C {
  using mine = IC<bool, IsMC<T>>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SB4bC {
  using mine = typename CPC<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b4ac = SB4C<long>::rd<char>;
using b4bc = GetMine<SB4C<long>>;
using b4bac = SB4bC<long>::rd<char>;
using b4bbc = GetMine<SB4bC<long>>;

// 3f. A partial specialization whose match reads the miss (the match fails
//     in one world).
template <class X, class = void> struct PM { using type = Other; };
template <class X> struct PM<X, typename EnIf<__is_same(TA<X>, Meta)>::type> { using type = Meta; };
template <class T> struct SB5 {
  using mine = typename PM<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b5a = SB5<long>::rd<char>;
using b5b = GetMine<SB5<long>>;
template <class X, class = void> struct PMC { using type = Other; };
template <class X> struct PMC<X, typename EnIf<__is_same(TAC<X>, Meta)>::type> { using type = Meta; };
template <class T> struct SB5C {
  using mine = typename PMC<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using b5ac = SB5C<long>::rd<char>;
using b5bc = GetMine<SB5C<long>>;

// 3g. An alias key in a function template's signature, deduced in a member
//     and at namespace scope.
template <class X> TA<X> sigf(X);
template <class T> struct SB6c {
  using mine = decltype(sigf(T()));
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class X> using RA = decltype(sigf(X()));
using b6a = SB6c<long>::rd<char>;
using b6b = GetMine<SB6c<long>>;
using b6r = RA<long>;
template <class X> TAC<X> sigfc(X);
template <class T> struct SB6cC {
  using mine = decltype(sigfc(T()));
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class X> using RAC = decltype(sigfc(X()));
using b6ac = SB6cC<long>::rd<char>;
using b6bc = GetMine<SB6cC<long>>;
using b6rc = RAC<long>;

// 3h. Outside classes: a variable template's declared type, a function
//     signature with a default template argument key, and one with a
//     concept-id.
template <class X> TA<X> vt;
template <class X> using VA = decltype(vt<X>);
template <class X, class D = TA<X>> D sigd(X);
template <class X> using VB = decltype(sigd(X()));
template <class X> IC<bool, IsM<X>> sigc(X);
template <class X> using VC = decltype(sigc(X()));
using v1a = VA<long>;
using v1b = VB<long>;
using v1c = VC<long>;
template <class X> TAC<X> vtc;
template <class X> using VAC = decltype(vtc<X>);
template <class X, class D = TAC<X>> D sigdc(X);
template <class X> using VBC = decltype(sigdc(X()));
template <class X> IC<bool, IsMC<X>> sigcc(X);
template <class X> using VCC = decltype(sigcc(X()));
using v1ac = VAC<long>;
using v1bc = VBC<long>;
using v1cc = VCC<long>;

// 3i. A nested member of a member class template reading the enclosing
//     template's alias key.
template <class T> struct NM {
  template <class V> struct In {
    using mine = TA<T>;
    template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
  };
};
using k1a = NM<long>::In<int>::rd<char>;
using k1b = GetMine<NM<long>::In<int>>;
template <class T> struct NMC {
  template <class V> struct In {
    using mine = TAC<T>;
    template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
  };
};
using k1ac = NMC<long>::In<int>::rd<char>;
using k1bc = GetMine<NMC<long>::In<int>>;

// 3j. A static member function's return type, a field's type and a member
//     class's base-clause, each through the alias key.
template <class T> struct SL1 {
  static TA<T> f();
  TA<T> m;
  struct Nb : Pick<__is_same(TA<T>, Meta), MB, OB>::type {};
};
template <class X> using LA = decltype(X::f());
template <class X> using LB = decltype(X::m);
template <class X> using LC = typename X::Nb::type;
using l1a = LA<SL1<long>>;
using l1b = LB<SL1<long>>;
using l1c = LC<SL1<long>>;
template <class T> struct SL1C {
  static TAC<T> f();
  TAC<T> m;
  struct Nb : Pick<__is_same(TAC<T>, Meta), MB, OB>::type {};
};
using l1ac = LA<SL1C<long>>;
using l1bc = LB<SL1C<long>>;
using l1cc = LC<SL1C<long>>;

// 3k. A member alias template's default template argument; a member of a
//     partial specialization and of an explicit specialization.
template <class T> struct SM1 {
  template <class U, class D = TA<T>> using rd = Pick<sizeof(U) == 1, D, int>;
};
template <class T> struct SM2 {};
template <class T> struct SM2<T *> {
  using mine = TA<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SM3 {};
template <> struct SM3<int> {
  using mine = TA<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using m1a = SM1<long>::rd<char>;
using m1b = SM2<long *>::rd<char>;
using m1c = SM3<int>::rd<char>;
template <class T> struct SM1C {
  template <class U, class D = TAC<T>> using rd = Pick<sizeof(U) == 1, D, int>;
};
template <class T> struct SM2C {};
template <class T> struct SM2C<T *> {
  using mine = TAC<T>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
template <class T> struct SM3C {};
template <> struct SM3C<int> {
  using mine = TAC<long>;
  template <class U> using rd = Pick<sizeof(U) == 1, mine, int>;
};
using m1ac = SM1C<long>::rd<char>;
using m1bc = SM2C<long *>::rd<char>;
using m1cc = SM3C<int>::rd<char>;

// 3l. A nested alias key that is charged, linked by delegation from the alias
//     that substitutes it: the outer alias is not certified either.
template <class T> using NIn = typename TrB<T>::type;
template <class T> using NOut = typename Pick<sizeof(T) != 0, NIn<T>, int>::type;
using n1 = NOut<long>;
template <class T> using NInC = typename TrBC<T>::type;
template <class T> using NOutC = typename Pick<sizeof(T) != 0, NInC<T>, int>::type;
using n1c = NOutC<long>;

// 4. Rule M, the member bit at the lookup: a class member lookup that finds
//    a member whose own declaration missed charges the reader, whatever the
//    state of the class; a member typedef that missed sets its own bit and
//    not the class's, so readers of unrelated members stay certified.

// 4a. A helper alias over a missed member, first substituted inside the
//     class's own instantiation (a member alias template names it), then
//     named again at namespace scope. The opposite order is a separate unit.
template <class T> struct SD2 {
  using mine = typename TrB<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, GetMine<SD2>, int>;
};
using d1a = SD2<long>::rd<char>;
using d1b = GetMine<SD2<long>>;
template <class T> struct SD2C {
  using mine = typename TrBC<T>::type;
  template <class U> using rd = Pick<sizeof(U) == 1, GetMine<SD2C>, int>;
};
using d1ac = SD2C<long>::rd<char>;
using d1bc = GetMine<SD2C<long>>;

// 4b. A class with one alias-missed typedef: members that do not read it
//     stay certified (`GetBad` is the flip reader of the missed one); a
//     member declared in a class whose base choice missed, found in the
//     class itself (`GetOwn`: charged with the class, WP-5834).
template <class T> struct CL1 {
  using bad = TA<T>;
  using good = int;
  template <class U> using rd = Pick<sizeof(U) == 1, good, int>;
  template <class U> using rd2 = U;
  template <class U> using rd3 = Pick<sizeof(U) == 1, typename CL1::good, int>;
};
template <class X> using GetGood = typename X::good;
template <class X> using GetBad = typename X::bad;
template <class X> using GetOwn = typename X::own;
using cl1a = CL1<long>::rd<char>;
using cl1b = CL1<long>::rd2<char>;
using cl1c = CL1<long>::rd3<char>;
using cl1d = GetGood<CL1<long>>;
using cl1bad = GetBad<CL1<long>>;
using cl1own = GetOwn<SN<long>>;

// 4c. A class with one directly missed typedef: unrelated members read.
template <class T> struct CL2 {
  using bad = typename TrB<T>::type;
  using good = int;
  static constexpr int k = 3;
  static int f();
};
template <class X> using GetK = IC<int, X::k>;
template <class X> using GetF = decltype(X::f());
using cl2a = GetGood<CL2<long>>;
using cl2b = GetK<CL2<long>>;
using cl2c = GetF<CL2<long>>;
using cl2bad = GetBad<CL2<long>>;

// 5. Rule P, the pattern bit at key open: a partial specialization of a
//    member template of a non-template class whose arguments name, at the
//    definition, an unqualified `v` found through a chosen base.
struct N2 : SN<long> {
  template <class U, class = void> struct Pa { static constexpr int value = 2; };
  template <class U> struct Pa<U, typename EnIf<sizeof(U) == v>::type> { static constexpr int value = 1; };
};
constexpr int f9ca = N2::Pa<char>::value;
struct N2C : SNC<long> {
  template <class U, class = void> struct Pa { static constexpr int value = 2; };
  template <class U> struct Pa<U, typename EnIf<sizeof(U) == v>::type> { static constexpr int value = 1; };
};
constexpr int f9cac = N2C::Pa<char>::value;

// 6. Rule B, base readers without a member lookup (charged at the
//    completion link, or by argument-dependent lookup): a derived-to-base
//    pointer conversion in overload resolution inside a member and at a
//    namespace-scope key, `__is_base_of`, `__is_convertible` through an
//    inherited conversion function, argument-dependent lookup through an
//    associated base's friend, and an inherited conversion function in an
//    implicit conversion.
Meta c3pick(const MB *);
Other c3pick(const void *);
Meta icf(Meta);
Other icf(...);
template <class T> struct SC3a {
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(c3pick(static_cast<SN<T> *>(nullptr))), int>;
};
template <class X> using NA = decltype(c3pick(static_cast<X *>(nullptr)));
template <class X> using NB = IC<bool, __is_base_of(MB, X)>;
template <class X> using NE2 = IC<bool, __is_convertible(X, Meta)>;
template <class T> struct SI1 {
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(adlf(dv<SN<T> &>())), int>;
};
template <class X> using IA = decltype(adlf(dv<X &>()));
template <class X> using ICv = decltype(icf(dv<X &>()));
using c3a = SC3a<long>::rd<char>;
using c3na = NA<SN<long>>;
using c3nb = NB<SN<long>>;
using c3ne = NE2<SN<long>>;
using i1a = SI1<long>::rd<char>;
using i1b = IA<SN<long>>;
using i1c = ICv<SN<long>>;
template <class T> struct SC3aC {
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(c3pick(static_cast<SNC<T> *>(nullptr))), int>;
};
template <class T> struct SI1C {
  template <class U> using rd = Pick<sizeof(U) == 1, decltype(adlf(dv<SNC<T> &>())), int>;
};
using c3ac = SC3aC<long>::rd<char>;
using c3nac = NA<SNC<long>>;
using c3nbc = NB<SNC<long>>;
using c3nec = NE2<SNC<long>>;
using i1ac = SI1C<long>::rd<char>;
using i1bc = IA<SNC<long>>;
using i1cc = ICv<SNC<long>>;

// 7. A namespace-scope template's definition-time read: a default template
//    argument naming a non-dependent member of a class whose choice missed
//    is read by the class template's extent (its head's reads, section 9).
template <class U, int N = SN<long>::v> struct In3 { static constexpr int value = N; };
template <class U> using G3 = IC<int, In3<U>::value>;
using f9da = G3<char>;
template <class U, int N = SNC<long>::v> struct In3C { static constexpr int value = N; };
template <class U> using G3C = IC<int, In3C<U>::value>;
using f9dac = G3C<char>;

// 8. Rule O, order independence: the account of a holder is a function of
//    what it consumed, never of what the unit computed before. Here, an
//    aggregate initialization with a base element (a satisfaction key over a
//    class whose base, or whose member's type, is a missed choice), with the
//    key formed before the property is checked at namespace scope. The
//    opposite orders of this shape and of section 4a, and order twins for an
//    alias key, a satisfaction cache, an on-demand part and a class
//    completion, are separate units.
struct Ag1 { int a; };
struct Ag2 { int a, b; };
template <class T> concept KAgg = requires { T{{1, 2}, 3}; };
template <class T> using KAg = IC<bool, KAgg<T>>;
template <class T> struct Agw : Pick<__is_same(typename TrB<T>::type, Meta), Ag2, Ag1>::type { int x; };
template <class T> struct AgM { typename Pick<__is_same(typename TrB<T>::type, Meta), Ag2, Ag1>::type b; int x; };
using ag1 = KAg<Agw<long>>;
using ag2 = KAg<AgM<long>>;
static_assert(KAgg<Agw<long>> || true);
static_assert(KAgg<AgM<long>> || true);
template <class T> struct Agc : Pick<__is_same(typename TrBC<T>::type, Meta), Ag2, Ag1>::type { int x; };
template <class T> struct AgMc { typename Pick<__is_same(typename TrBC<T>::type, Meta), Ag2, Ag1>::type b; int x; };
using ag1c = KAg<Agc<long>>;
using ag2c = KAg<AgMc<long>>;
static_assert(KAgg<Agc<long>> || true);
static_assert(KAgg<AgMc<long>> || true);

// 9. Head reads: rule L and M reads in a template's defining head (a default
//    template argument found through a chosen base) and in a variable
//    template's initializer are its pattern's, read by every key that
//    substitutes it (rule P) and every lookup that finds it (rule M): a member
//    class template of a non-template class with a type and a non-type default,
//    the same member of a class template's instantiation, a member function
//    template's default seen through `decltype`, a member variable template's
//    initializer. `NH2b` reads it in the body. Gaps: extent-head-gaps.cpp.
struct NH2 : SN<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH2b : SN<long> { template <class U> struct In { using mine = type; }; };
struct NH6 : SN<long> { template <class U, int V = v> struct In { static constexpr int val = V; }; };
struct NH3 : SN<long> { template <class U, class V = type> static V f(U); };
template <class T> struct TH4 : SN<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH5 : SN<long> { template <class U> static constexpr int w = v; };
template <class U> using H2 = GetMine<typename NH2::template In<U>>;
template <class U> using H2b = GetMine<typename NH2b::template In<U>>;
template <class U> using H6 = IC<int, NH6::template In<U>::val>;
template <class U> using H3 = decltype(NH3::f(dv<U>()));
template <class U> using H4 = GetMine<typename TH4<int>::template In<U>>;
template <class U> using H5 = IC<int, NH5::w<U>>;
using h2 = H2<char>;
using h2b = H2b<char>;
using h6 = H6<char>;
using h3 = H3<char>;
using h4 = H4<char>;
using h5 = H5<char>;
struct NH2C : SNC<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH6C : SNC<long> { template <class U, int V = v> struct In { static constexpr int val = V; }; };
struct NH3C : SNC<long> { template <class U, class V = type> static V f(U); };
template <class T> struct TH4C : SNC<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH5C : SNC<long> { template <class U> static constexpr int w = v; };
template <class U> using H2C = GetMine<typename NH2C::template In<U>>;
template <class U> using H6C = IC<int, NH6C::template In<U>::val>;
template <class U> using H3C = decltype(NH3C::f(dv<U>()));
template <class U> using H4C = GetMine<typename TH4C<int>::template In<U>>;
template <class U> using H5C = IC<int, NH5C::w<U>>;
using h2c = H2C<char>;
using h6c = H6C<char>;
using h3c = H3C<char>;
using h4c = H4C<char>;
using h5c = H5C<char>;
// 9b. The same at namespace scope: an alias template's aliased type, a
//     variable template's initializer (its specialization reads the bit,
//     also when a use at namespace scope formed it first) and a function
//     template's default template argument.
template <class U> using HA = typename Pick<sizeof(U) == 1, SN<long>::type, int>::type;
template <class U> constexpr int hv = SN<long>::v;
constexpr int hvpre = hv<long>;
template <class U> using HV = IC<int, hv<U>>;
template <class U, class V = SN<long>::type> V hf(U);
template <class U> using HF = decltype(hf(dv<U>()));
using ha = HA<char>;
using hvl = HV<long>;
using hvc = HV<char>;
using hfc = HF<char>;
template <class U> using HAC = typename Pick<sizeof(U) == 1, SNC<long>::type, int>::type;
template <class U> constexpr int hvC = SNC<long>::v;
constexpr int hvpreC = hvC<long>;
template <class U> using HVC = IC<int, hvC<U>>;
template <class U, class V = SNC<long>::type> V hfC(U);
template <class U> using HFC = decltype(hfC(dv<U>()));
using hac = HAC<char>;
using hvlc = HVC<long>;
using hvcc = HVC<char>;
using hfcc = HFC<char>;
