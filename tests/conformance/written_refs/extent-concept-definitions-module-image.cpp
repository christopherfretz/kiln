// Concepts whose definitions read `W<long>`'s exception specification
// after `vb` did (spec/ast.md §18.14.11, concept bits, WP-5125), in a
// module unit: each concept's bit is carried in its declaration image's
// `extent_miss`, so the importer's readers (a concept-id, a
// requires-clause, an abbreviated template) charge, also for a read in a
// nested requirement and in an overload set's explicit template argument
// (`C5`, `C6`), and the readers of the concepts whose operands are all
// dependent (`CD`, `CE`) stay certified; the dump is the one a replay of
// the unit gives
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
template <class T> using R5 = IC<bool, C5<T>>;
using r5 = R5<int>;
template <class T> requires C6<T> Meta f6(T);
Other f6(...);
template <class T> using F6 = decltype(f6(T{}));
using q6 = F6<int>;
template <class T> using RE = IC<bool, CE<T>>;
using re = RE<int>;
static_assert(!r5::value && __is_same(q6, Other) && re::value);
