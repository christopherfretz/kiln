// [temp.spec.partial.match], [temp.deduct.type]/20 (WP-4224): in template
// parameter matching, placeholder function-pointer and pointer-to-member-
// function patterns (`auto (*)(int)`, `auto (S::*)(int)`) require an exact
// exception-specification match, matching fixed (`int (*)(int)`) and dependent
// (`auto (*)(T)`) patterns and GCC 16.1 rather than converting `noexcept` to
// throwing only on the middle placeholder partial (clang's conversion across
// all three is tracked separately as WP-4272).
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 convert `noexcept` to throwing across all three placeholder patterns (WP-4272); the behaviour is kiln's (GCC 16.1)
//@ args: -std=c++23

inline int f_ne(int) noexcept { return 0; }
inline int f_th(int) { return 0; }

template <auto P> struct A { static constexpr int v = 1; };
template <auto *P> struct A<P> { static constexpr int v = 2; };
template <auto (*P)(int)> struct A<P> { static constexpr int v = 3; };
template <int (*P)(int)> struct A<P> { static constexpr int v = 4; };

static_assert(A<&f_ne>::v == 2);
static_assert(A<&f_th>::v == 4);

struct S {
  int fne(int) noexcept { return 0; }
  int fth(int) { return 0; }
};

template <auto P> struct M { static constexpr int v = 1; };
template <auto S::*P> struct M<P> { static constexpr int v = 2; };
template <auto (S::*P)(int)> struct M<P> { static constexpr int v = 3; };
template <int (S::*P)(int)> struct M<P> { static constexpr int v = 4; };

static_assert(M<&S::fne>::v == 2);
static_assert(M<&S::fth>::v == 4);
