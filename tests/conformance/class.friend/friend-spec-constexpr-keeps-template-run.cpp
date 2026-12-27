// [temp.friend]/1.3, [dcl.constexpr]/1: a friend declaration that names a
// function template specialization neither gives it `constexpr` or
// `consteval` nor takes one away: the specialization has what its template
// (or its explicit specialization) declares. So a function whose friend
// declaration leaves the specifier out is still usable in a constant
// expression, in a requires-expression, as a template argument and as an
// array bound (GCC 14/16; docs/status/deviations.md). WP-5928.
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization is no longer constexpr
//@ args: -std=c++23
//@ expect: run
//@ stdout: 5 5 6 5 5
#include "Inputs/friend-spec-constexpr.h"
extern "C" int printf(const char *, ...);

constexpr M<int> m{5};
static_assert(data(m) == 5);
static_assert(now(m) == 5);

constexpr M<int *> pm{6};
static_assert(pdata(pm) == 6);

template <int N> struct K { static constexpr int v = N; };
static_assert(K<data(m)>::v == 5);
template <class T> concept C = requires(T t) { typename K<f(T(5))>; };
static_assert(C<int>);
int arr[f(5)];
static_assert(sizeof arr == 5 * sizeof(int));
template <class T> constexpr bool noexc = noexcept(K<f(T(2))>{});
static_assert(noexc<int>);

// A member function template: with a template-id, or deduced ([temp.friend]/1.2).
static_assert(B{}.id<int>(5) == 5 && B{}.deduced(5) == 5);
static_assert(B{}.now<int>(5) == 5);
static_assert(B(5L).v == 5);
static_assert(static_cast<int *>(B{}) == nullptr);

// Not only the friend's arguments: also another specialization.
static_assert(f('a') == 'a' && N::q(5) == 5);

// An explicit specialization declared before or after the friend has its own.
static_assert(before(5) == 6 && after(5) == 6);
static_assert(before(5L) == 5 && after(5L) == 5);

// An explicit instantiation after the friend.
template int f<int>(int);

// [expr.const.imm]: the friend of an immediate-escalating function.
static_assert(escalates(5) == 5);

int main() {
  M<int> r{5};
  int (*p)(const M<int> &) = &data<int>;
  printf("%d %d %d %d %d\n", data(r), p(r), pdata(pm), now(m), escalates(5));
}
