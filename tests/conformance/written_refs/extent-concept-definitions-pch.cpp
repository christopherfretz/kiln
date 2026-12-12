// extent-concept-definitions-pch-include.cpp's prefix through a PCH
// (spec/ast.md §18.14.11, concept bits, WP-5125): the concepts' bits are
// carried by `extent_miss` in the snapshot, so every reader after it
// charges as with the prefix included as text (the same golden; the two
// files keep their code on the same lines).
//
//
//
//
//
//
//
//
//
//
//@ pch: Inputs/extent_concept_definitions_pch.h
//@ std: c++20
//@ args: -fclang-compat=22 -fkiln-written-ref-keys
//@ written-refs: extent-concept-definitions-pch.refs

//
template <class T> using R0 = IC<bool, C0<T>>;
using r0 = R0<int>;
template <class T> using R1 = IC<bool, C1<T>>;
using r1 = R1<int>;
template <class T> using R2 = IC<bool, C2<T>>;
using r2 = R2<int>;
template <class T> using R3 = IC<bool, C3<T>>;
using r3 = R3<int>;
template <class T> using R4 = IC<bool, C4<T>>;
using r4 = R4<int>;
template <class T> requires C1<T> Meta f1(T);
Other f1(...);
template <class T> using F1 = decltype(f1(T{}));
using q1 = F1<int>;
template <C2 T> Meta f2(T);
Other f2(...);
template <class T> using F2 = decltype(f2(T{}));
using q2 = F2<int>;
Meta f3(C3 auto);
Other f3(...);
template <class T> using F3 = decltype(f3(T{}));
using q3 = F3<int>;
template <class T> using N4 = IC<bool, requires { requires C4<T>; }>;
using n4 = N4<int>;
template <class T> using RC = IC<bool, CC<T>>;
using rc = RC<int>;
template <class T> using RD = IC<bool, CD<T>>;
using rd = RD<int>;
template <class T> requires CD<T> Meta fd(T);
Other fd(...);
template <class T> using FD = decltype(fd(T{}));
using qd = FD<int>;
static_assert(!r0::value && !r1::value && !r2::value && !r3::value && !r4::value);
static_assert(__is_same(q1, Other) && __is_same(q2, Other) && __is_same(q3, Other) && !n4::value);
static_assert(rc::value && rd::value && __is_same(qd, Meta));
template <class T> using R5 = IC<bool, C5<T>>;
using r5 = R5<int>;
template <class T> using R6 = IC<bool, C6<T>>;
using r6 = R6<int>;
template <class T> requires C7<T> Meta f7(T);
Other f7(...);
template <class T> using F7 = decltype(f7(T{}));
using q7 = F7<int>;
template <class T> using RE = IC<bool, CE<T>>;
using re = RE<int>;
static_assert(!r5::value && !r6::value && __is_same(q7, Other) && re::value);
