// The class bits of extent-class-committed-keys.cpp in a module unit
// (spec/ast.md §18.14.11, rule K): a key committed with misses in a class's
// declaration extent puts the class (or, in a class template's pattern, the
// member) in `extent_miss`, which the declaration image carries, so the
// importer's readers charge: a non-template class and its sibling, a nested
// class, an instantiation made in the importer (its dependent member's
// sibling stays complete), and a class whose bit a late charge set in the
// unit (`L1`, `LD<n1::Tag>`). The clean twins stay complete; the dump is
// the one a replay of the unit gives
// (extent-class-committed-keys-module-replay.cpp has the same golden).
//@ module: extent_class_committed_keys_mod=Inputs/extent_class_committed_keys_mod.cppm
//@ two-step
//@ written-refs: extent-class-committed-keys-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off -fkiln-bmi-image
//@ std: c++20
import extent_class_committed_keys_mod;
template <class T> using MT = IC<int, T::t::v>;
template <class T> using MS = IC<int, T::s>;
template <class T> using MI = IC<int, T::In::t::v>;
template <class T> using MZ = IC<int, sizeof(T)>;
template <class T> using LT = IC<long, T::t::value>;
template <class T> using LO = IC<long, T::o>;
using y1 = MT<Y>;
using y2 = MS<Y>;
using y3 = MZ<Y>;
using yc1 = MT<YC>;
using yc2 = MS<YC>;
using n1a = MT<N::In>;
using n1b = MI<N>;
using n1c = MS<N>;
using cd1 = MT<CD<long>>;
using cd2 = MS<CD<long>>;
using cn1 = MT<CN<int>>;
using cn2 = MS<CN<int>>;
using cdc1 = MT<CDC<long>>;
using l1 = LT<L1>;
using l1o = LO<L1>;
using ld1 = LT<ld>;
using ld2 = LO<ld>;
static_assert(y1::value == 2 && yc1::value == 1 && cd1::value == 2 && l1::value == 1);
