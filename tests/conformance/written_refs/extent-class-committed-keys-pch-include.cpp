// The class bits of extent-class-committed-keys.cpp across a prefix
// (spec/ast.md §18.14.11, rule K): the classes are defined in the prefix,
// every reader after it. A key committed with misses in a class's
// declaration extent charges the class (`Y`, its sibling `s`, the order
// twins, the nested `N::In` and the out-of-line nested `Q::In`, which
// leaves `Q`'s own member certified), the pattern of a class template whose
// non-dependent member committed it (`CN`), and the classes whose bit a
// late charge left pending in the prefix (`L1`, `L2`, `LD<n1::Tag>`, `L3`):
// they charge before or after the late charge in this file. `Z` and `L4`,
// defined here, reuse the prefix's keys and charge too. The clean twins
// stay complete or certified. The prefix is included as text;
// extent-class-committed-keys-pch.cpp has the same golden through a PCH.
//
//
//
//
//@ std: c++20
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ written-refs: extent-class-committed-keys-pch.refs

#include "Inputs/extent_class_committed_keys_pch.h"
template <class T> using MT = IC<int, T::t::v>;
template <class T> using MS = IC<int, T::s>;
template <class T> using MI = IC<int, T::In::t::v>;
template <class T> using MZ = IC<int, sizeof(T)>;
using y1 = MT<Y>;
using y2 = MS<Y>;
using y3 = MZ<Y>;
using yc1 = MT<YC>;
using yc2 = MS<YC>;
static_assert(y1::value == 2 && y2::value == 7 && yc1::value == 1 && yc2::value == 7);
using o1 = MT<O1>;
using o2 = MT<O2>;
using o3 = MT<O3>;
using oc1 = MT<OC1>;
static_assert(o1::value == 2 && o2::value == 2 && o3::value == 2 && oc1::value == 2);
using ne1 = MT<N::In>;
using ne2 = MI<N>;
using ne3 = MS<N>;
using nc1 = MT<NCl::In>;
using nc2 = MI<NCl>;
using nc3 = MS<NCl>;
using q1 = MT<Q::In>;
using q2 = MI<Q>;
using q3 = MS<Q>;
static_assert(ne1::value == 2 && ne2::value == 2 && q1::value == 2 && q2::value == 2 && q3::value == 7);
using cd1 = MT<CD<long>>;
using cd2 = MS<CD<long>>;
using ce2 = MS<CE<long>>;
using ce1 = MT<CE<long>>;
using cn1 = MT<CN<int>>;
using cn2 = MS<CN<int>>;
using ci1 = MI<CI<long>>;
static_assert(cd1::value == 2 && ce1::value == 2 && cn1::value == 2 && ci1::value == 2);
using cdc1 = MT<CDC<long>>;
using cdc2 = MS<CDC<long>>;
using cnc1 = MT<CNC<int>>;
using cnc2 = MS<CNC<int>>;
struct Z { using t = NX<long>; static constexpr int s = 7; };
using z1 = MT<Z>;
using z2 = MS<Z>;
struct ZC { using t = NC<long>; static constexpr int s = 7; };
using zc1 = MT<ZC>;
using zc2 = MS<ZC>;
template <class T> using LT = IL<long, T::t::value>;
template <class T> using LO = IL<long, T::o>;
template <class T> using LZ = IL<long, sizeof(T)>;
template <class T> using LI = IL<long, T::In::t::value>;
using l1 = LT<L1>;
using l1o = LO<L1>;
using l2 = LI<L2>;
using ld1 = LT<LD<n1::Tag>>;
using ld2 = LO<LD<n1::Tag>>;
struct L4 { using t = LA<n1::Tag>; static constexpr long o = 3; };
static_assert(l1::value == 1 && ld1::value == 1);
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});
using l1z = LZ<L1>;
using l3 = LT<L3>;
using l4 = LT<L4>;
using l4o = LO<L4>;
using m1 = LT<M1>;
using m1o = LO<M1>;
using md1 = LT<MD<n2::Tag>>;
using md2 = LO<MD<n2::Tag>>;
long x2 = p2(n2::Tag{});
using m1z = LZ<M1>;
