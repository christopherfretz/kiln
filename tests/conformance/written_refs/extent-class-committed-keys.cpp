// A key committed with misses inside a class's declaration extent charges
// that extent (rule K, spec/ast.md §18.14.11): `NX<long>` (an alias over
// `TrB<long>::type`, which reads `W<long>`'s unkeyed exception
// specification) committed in a member typedef of `Y` puts `Y` in
// `extent_miss`, so a later key over `Y` (`MT<Y>`, reading `Y::t`) charges.
// Its value flips with `W` (`Other::v` = 2 over `sizeof(int)`, `Meta::v` = 1
// over `sizeof(long)`; the `static_assert`s pin the first world, and clang 19
// and 22 agree on both). The clean twins (`NC`, over `__is_same`) stay
// complete.
// 1. A non-template class: its bit is class-wide, so a sibling member that
//    reads no miss (`MS<Y>`) charges as well.
// 2. Order twins: the key used before the class (`NX1<long>`) or first in
//    the class (`NX2<long>`), and a reused key.
// 3. Nested classes: a nested class defined in its enclosing class charges
//    it; one defined out of line charges only its own readers.
// 4. Members of class template instantiations: a dependent member is a
//    member extent of its own, so its sibling stays complete (`MS<CD<long>>`,
//    in either order); a non-dependent member's miss is the pattern's, read
//    by every instantiation.
// 5. A late charge (WP-5121): `LA<n1::Tag>` is certified when the class
//    commits it and charged at the end of the unit, when its deduction
//    diverges; the class's bit is published pending, so its readers charge,
//    before or after the second call, and a dependent member's sibling stays
//    complete. In the clean world (`n2`) nothing diverges and every reader
//    stays certified.
//@ std: c++20
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ written-refs: extent-class-committed-keys.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta { static constexpr int v = 1; };
struct Other { static constexpr int v = 2; };
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using NX = typename TrB<T>::type;
template <class T> using NX1 = typename TrB<T>::type;
template <class T> using NX2 = typename TrB<T>::type;
template <class T> using NX3 = typename TrB<T>::type;
template <class T> using NX4 = typename TrB<T>::type;
template <class T> using NX5 = typename TrB<T>::type;
template <class T> using NC = typename TrBC<T>::type;
template <class T> using MT = IC<int, T::t::v>;
template <class T> using MS = IC<int, T::s>;
template <class T> using MI = IC<int, T::In::t::v>;
template <class T> using MZ = IC<int, sizeof(T)>;

// 1. Charged (`MT<Y>`, its sibling `MS<Y>`, the class `MZ<Y>`); the clean
//    twin `YC` is complete.
struct Y { using t = NX<long>; static constexpr int s = 7; };
using y1 = MT<Y>;
using y2 = MS<Y>;
using y3 = MZ<Y>;
static_assert(y1::value == 2 && y2::value == 7);
struct YC { using t = NC<long>; static constexpr int s = 7; };
using yc1 = MT<YC>;
using yc2 = MS<YC>;
using yc3 = MZ<YC>;
static_assert(yc1::value == 1 && yc2::value == 7);

// 2. Order twins: `NX1<long>` committed at namespace scope first and reused
//    in `O1`; `NX2<long>` committed in `O2` first and reused at namespace
//    scope; `NX<long>` reused in `O3`. All charge.
using o1pre = NX1<long>;
struct O1 { using t = NX1<long>; };
using o1 = MT<O1>;
struct O2 { using t = NX2<long>; };
using o2post = NX2<long>;
using o2 = MT<O2>;
struct O3 { using t = NX<long>; };
using o3 = MT<O3>;
static_assert(o1::value == 2 && o2::value == 2 && o3::value == 2);
using oc1pre = NC<int>;
struct OC1 { using t = NC<int>; };
using oc1 = MT<OC1>;

// 3. Nested classes: `N::In`, read directly and through `N`, and `N`'s own
//    sibling member, charge; the clean twin is complete. `Q::In`, defined
//    out of line, charges when read directly and through `Q`, but `Q`'s
//    own member stays certified: `Q`'s extent closed before the key.
struct N { struct In { using t = NX3<long>; }; static constexpr int s = 7; };
using ne1 = MT<N::In>;
using ne2 = MI<N>;
using ne3 = MS<N>;
static_assert(ne1::value == 2 && ne2::value == 2);
struct NCl { struct In { using t = NC<long>; }; static constexpr int s = 7; };
using nc1 = MT<NCl::In>;
using nc2 = MI<NCl>;
using nc3 = MS<NCl>;
struct Q { struct In; static constexpr int s = 7; };
struct Q::In { using t = NX2<long>; };
using q1 = MT<Q::In>;
using q2 = MI<Q>;
using q3 = MS<Q>;
static_assert(q1::value == 2 && q2::value == 2 && q3::value == 7);

// 4. Class template instantiations. `CD<long>`: the dependent member `t`
//    charges, its sibling `s` stays complete whether it is read first
//    (`CE`) or last (`CD`). `CN<int>`: the non-dependent member's miss is
//    the pattern's, so the instantiation charges as a whole. A nested class
//    of an instantiation charges the same way. The clean twins are complete.
template <class U> struct CD { using t = NX4<U>; static constexpr int s = 7; };
using cd1 = MT<CD<long>>;
using cd2 = MS<CD<long>>;
template <class U> struct CE { using t = NX4<U>; static constexpr int s = 7; };
using ce2 = MS<CE<long>>;
using ce1 = MT<CE<long>>;
template <class U> struct CN { using t = NX5<long>; static constexpr int s = 7; };
using cn1 = MT<CN<int>>;
using cn2 = MS<CN<int>>;
template <class U> struct CI { struct In { using t = NX4<U>; }; };
using ci1 = MI<CI<long>>;
static_assert(cd1::value == 2 && ce1::value == 2 && cn1::value == 2 && ci1::value == 2);
template <class U> struct CDC { using t = NC<U>; static constexpr int s = 7; };
using cdc1 = MT<CDC<long>>;
using cdc2 = MS<CDC<long>>;
template <class U> struct CNC { using t = NC<long>; static constexpr int s = 7; };
using cnc1 = MT<CNC<int>>;
using cnc2 = MS<CNC<int>>;

// 5. Late charges. Charged world: `p1(n1::Tag{})` passes the step its first
//    deduction failed at once `f1` is declared.
template <class T, T V> struct IL { static constexpr T value = V; };
template <class T> using LT = IL<long, T::t::value>;
template <class T> using LO = IL<long, T::o>;
template <class T> using LZ = IL<long, sizeof(T)>;
namespace n1 { struct Tag {}; }
template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
constexpr long p1(...) { return 1; }
template <class U> using LA = IL<long, p1(U{})>;
struct L1 { using t = LA<n1::Tag>; static constexpr long o = 3; };
using l1 = LT<L1>;
using l1o = LO<L1>;
struct L2 { struct In { using t = LA<n1::Tag>; }; static constexpr long o = 3; };
template <class T> using LI = IL<long, T::In::t::value>;
using l2 = LI<L2>;
template <class U> struct LD { using t = LA<U>; static constexpr long o = 3; };
using ld1 = LT<LD<n1::Tag>>;
using ld2 = LO<LD<n1::Tag>>;
struct L3 { using t = LA<n1::Tag>; };
static_assert(l1::value == 1 && ld1::value == 1);
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});
using l1z = LZ<L1>;
using l3 = LT<L3>;

// Clean world: nothing declares `f2`.
namespace n2 { struct Tag {}; }
template <class T> auto p2(T t) -> decltype(f2(t), 0) { return 0; }
constexpr long p2(...) { return 1; }
template <class U> using LB = IL<long, p2(U{})>;
struct M1 { using t = LB<n2::Tag>; static constexpr long o = 3; };
using m1 = LT<M1>;
using m1o = LO<M1>;
template <class U> struct MD { using t = LB<U>; static constexpr long o = 3; };
using md1 = LT<MD<n2::Tag>>;
using md2 = LO<MD<n2::Tag>>;
long x2 = p2(n2::Tag{});
using m1z = LZ<M1>;
