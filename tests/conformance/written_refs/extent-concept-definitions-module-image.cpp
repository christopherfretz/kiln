// Concepts whose definitions read `W<long>`'s exception specification
// after `vb` did (spec/ast.md §18.14.11, concept bits, WP-5125), in a
// module unit: each concept's bit is carried in its declaration image's
// `extent_miss`, so the importer's readers (a concept-id, a
// requires-clause, an abbreviated template) charge, and the readers of the
// concept whose operands are all dependent (`CD`) stay certified; the
// dump is the one a replay of the unit gives
// (extent-concept-definitions-module-replay.cpp has the same golden).
//@ module: extent_concept_definitions_mod=Inputs/extent_concept_definitions_mod.cppm
//@ two-step
//@ written-refs: extent-concept-definitions-module.refs
//@ args: -fclang-compat=22 -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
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
