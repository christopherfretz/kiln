// [class.prop]/1, [expr.prim.lambda.closure]/13: whether a closure type is
// trivially copyable does not depend on an earlier question about its copy
// assignment operator, which declares that operator. The capture's class
// holds a class with a non-trivial copy assignment operator, such as
// `std::pair` (WP-5832).
//@ std: c++20
//@ expect: compile-ok
#include <utility>
struct Assign { int i; Assign &operator=(const Assign &); };
struct HoldsPair { std::pair<int, int> p; };
struct HoldsAssign { Assign a; };
extern HoldsPair pair;
extern HoldsAssign assign;
inline auto l1 = [c = pair] {};
inline auto l2 = [c = assign] {};
inline auto l3 = [c = pair]() mutable {};
struct Member { decltype(l3) l; };
template <class T> constexpr bool copyable = __is_trivially_copyable(T);

static_assert(!__is_trivially_copyable(decltype(l1)));
static_assert(!__is_assignable(decltype(l1) &, const decltype(l1) &));
static_assert(!__is_trivially_copyable(decltype(l1)));
static_assert(!copyable<decltype(l1)>);

static_assert(!__is_trivially_copyable(decltype(l2)));
static_assert(!__is_assignable(decltype(l2) &, const decltype(l2) &));
static_assert(!__is_trivially_copyable(decltype(l2)));

static_assert(!__is_trivially_copyable(Member));
static_assert(!__is_assignable(Member &, const Member &));
static_assert(!__is_assignable(decltype(l3) &, decltype(l3)));
static_assert(!__is_trivially_copyable(Member));
static_assert(!__is_trivially_copyable(decltype(l3)));
