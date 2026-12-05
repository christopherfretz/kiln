// CWG 1558 ([temp.alias], [temp.spec.partial.match]) with [temp.deduct.type]/20
// (CWG2900 wording): in `Dep<T *, N>`, N has type `typename T::type`. For
// HasShort that is short, while Dep's corresponding template parameter has
// type int, so deduction fails and the primary template is used. GCC 16.1
// agrees; clang 19/22 match the partial specialization
// (docs/status/deviations.md). For HasInt the types agree and the partial
// specialization matches.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++23
//@ skip(clang): clang matches the partial specialization although the deduced NTTP type (short) differs from the primary's parameter type (int); [temp.deduct.type]/20 makes deduction fail (GCC agrees)

struct HasInt { using type = int; };
struct HasShort { using type = short; };
template <class T, int N = 0> struct Dep { static constexpr int v = 1; };
template <class T, typename T::type N> struct Dep<T *, N> { static constexpr int v = 2; };
static_assert(Dep<HasShort *, 0>::v == 1);
static_assert(Dep<HasInt *, 0>::v == 2);
