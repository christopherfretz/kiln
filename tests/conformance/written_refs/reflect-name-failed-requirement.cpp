// A name in a reflect-expression's operand fails in a requirement, and the
// substitution goes on or is rejected. The key of an alias, a default template
// argument and a template parameter's type is committed with one miss; a
// rejected match or deduction and two overloads that differ only in the
// operand end without a fault of the table's check (WP-5560 on WP-5613,
// spec/ast.md 18.14.3, 18.14.12).
// [expr.reflect], [expr.prim.req], [temp.deduct.general]/8.
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: reflect-name-failed-requirement.refs
//@ skip(clang): clang does not implement P2996 reflection

struct N {};
struct S {
  int size;
};

// An alias template's body.
template <class T>
using Alias = int[requires { ^^T::size; } ? 1 : 2];
static_assert(sizeof(Alias<S>) == sizeof(int));
static_assert(sizeof(Alias<N>) == 2 * sizeof(int));

// A default template argument.
template <class T, bool B = requires { ^^T::size; }>
struct Default {
  static constexpr bool value = B;
};
static_assert(Default<S>::value);
static_assert(!Default<N>::value);

// A template parameter's type.
template <class T, int (*P)[requires { ^^T::size; } ? 1 : 2] = nullptr>
struct Param {};
Param<S> ps;
Param<N> pn;

// A partial specialization rejected by the requirement's answer.
template <class T, class = void>
struct Match {
  static constexpr int value = 0;
};
template <class T>
struct Match<T, decltype((void)sizeof(int[requires { ^^T::size; } ? 1 : -1]))> {
  static constexpr int value = 1;
};
static_assert(Match<S>::value == 1);
static_assert(Match<N>::value == 0);

// A deduction rejected by it.
template <class T>
constexpr int call(int (*)[requires { ^^T::nope; } ? 1 : -1]) { return 1; }
template <class T>
constexpr int call(...) { return 0; }
static_assert(call<N>(0) == 0);

// Two overloads that differ only behind `^^`.
template <class T>
constexpr int pick(decltype((void)^^T::na) *) { return 1; }
template <class T>
constexpr int pick(decltype((void)^^T::nb) *) { return 2; }
template <class T>
constexpr int pick(...) { return 0; }
static_assert(pick<N>(0) == 0);
