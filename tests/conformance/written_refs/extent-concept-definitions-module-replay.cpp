// extent-concept-definitions-module-image.cpp's unit replayed by the
// importer (spec/ast.md §18.14.11, concept bits, WP-5125): the importer
// sets the concepts' bits by parsing the unit; the same golden (the two
// files keep their code on the same lines).
//
//
//
//
//
//
//@ module: extent_concept_definitions_mod=Inputs/extent_concept_definitions_mod.cppm
//@ written-refs: extent-concept-definitions-module.refs
//@ args: -fclang-compat=22 -fkiln-written-ref-keys
//@ std: c++20
//
import extent_concept_definitions_mod;
template <class T> using R1 = IC<bool, C1<T>>;
using r1 = R1<int>;
template <class T> requires C2<T> Meta f2(T);
Other f2(...);
template <class T> using F2 = decltype(f2(T{}));
using q2 = F2<int>;
Meta f3(C3 auto);
Other f3(...);
template <class T> using F3 = decltype(f3(T{}));
using q3 = F3<int>;
template <class T> using RD = IC<bool, CD<T>>;
using rd = RD<int>;
static_assert(!r1::value && __is_same(q2, Other) && __is_same(q3, Other) && rd::value);
template <class T> using R5 = IC<bool, C5<T>>;
using r5 = R5<int>;
template <class T> requires C6<T> Meta f6(T);
Other f6(...);
template <class T> using F6 = decltype(f6(T{}));
using q6 = F6<int>;
template <class T> using RE = IC<bool, CE<T>>;
using re = RE<int>;
static_assert(!r5::value && __is_same(q6, Other) && re::value);
