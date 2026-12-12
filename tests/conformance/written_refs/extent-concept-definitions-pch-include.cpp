// A concept definition holds its constraint-expression's non-dependent
// reads (spec/ast.md §18.14.11, concept bits, WP-5125). `W<long>`'s
// exception specification is instantiated by `C0`'s constraint (cold, read
// by `r0a` before `vb`) and read again by `vb` and by the constraints of
// `C1`..`C4` (a plain operand, a lambda's body, a generic lambda's body,
// the operand of a dependent atom): each sets its concept's bit, so every
// reader charges, before or after `vb`, after a satisfaction check outside
// every key (the `static_assert`), through a concept-id, a requires-clause,
// a type-constraint, an abbreviated template and a nested requirement. The
// clean lambda's concept (`CC`) leaves its readers complete; the concept
// whose operands are all dependent (`CD`) leaves them certified. `C5`..`C7`
// read it in a nested requirement, an overload set's explicit template
// argument and a lambda parameter's default argument (charged); `CE`'s
// operands there are all dependent (certified). The prefix is included as
// text; extent-concept-definitions-pch.cpp has the same golden through a
// PCH.
//@ std: c++20
//@ args: -fclang-compat=22 -fkiln-written-ref-keys
//@ written-refs: extent-concept-definitions-pch.refs

#include "Inputs/extent_concept_definitions_pch.h"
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
