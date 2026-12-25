// [temp.friend]/1.3, [dcl.constexpr]/1: a friend that names a function
// template specialization and leaves out its `constexpr` or `consteval`,
// from a precompiled header: the specializations are still constexpr or
// immediate in the consumer, those the header instantiated
// (`template struct M<int>;`) and those the consumer does. WP-5928.
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization is no longer constexpr
//@ args: -std=c++23
//@ expect: run
//@ pch: Inputs/friend-spec-constexpr.h
//@ stdout: 5 7 6
extern "C" int printf(const char *, ...);
constexpr M<int> m{5};
constexpr M<long> l{7};
constexpr M<int *> p{6};
static_assert(data(m) == 5 && now(m) == 5 && f(5) == 5 && after(5) == 6);
static_assert(data(l) == 7 && now(l) == 7 && f(5L) == 5 && after(5L) == 5);
static_assert(pdata(p) == 6 && B(5L).v == 5 && B{}.deduced(5) == 5);
int arr[data(l)];
int main() { printf("%d %d %d\n", data(m), int(sizeof arr / sizeof(int)), pdata(p)); }
