// [dcl.align]/6, [temp.spec.partial.general], GNU `aligned`: a partial
// specialization of a variable template has the strictest alignment of its
// declarations before the use; a declaration that is not a definition may
// leave an `alignas` out. As g++ 13, 14 and 16.1; clang takes the first
// declaration's alone. The template itself: template-redecl-var-alignas.cpp. spec/sema-templates.md "Attributes of a
// specialization", Deviation (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-gnu-alignof-expression
//@ skip(clang): clang 19 and 22 take the alignment of the first declaration alone
#define ALIGNED(n) __attribute__((aligned(n)))
template <class T, int N> T v = T();

// GNU `aligned`: later, on both, on the first alone, stricter on the first.
template <class T> extern T v<T, 1>;
template <class T> ALIGNED(64) T v<T, 1> = 1;
static_assert(alignof(v<int, 1>) == 64);
template <class T> extern ALIGNED(32) T v<T, 2>;
template <class T> ALIGNED(64) T v<T, 2> = 1;
static_assert(alignof(v<int, 2>) == 64);
template <class T> extern ALIGNED(64) T v<T, 3>;
template <class T> T v<T, 3> = 1;
static_assert(alignof(v<int, 3>) == 64);
template <class T> extern ALIGNED(64) T v<T, 4>;
template <class T> ALIGNED(32) T v<T, 4> = 1;
static_assert(alignof(v<int, 4>) == 64);

// `alignas` on the definition alone.
template <class T> extern T v<T, 5>;
template <class T> alignas(64) T v<T, 5> = 1;
static_assert(alignof(v<int, 5>) == 64);

// A middle declaration, one after an aligned definition, no definition.
template <class T> extern T v<T, 6>;
template <class T> extern ALIGNED(64) T v<T, 6>;
template <class T> ALIGNED(16) T v<T, 6> = 1;
static_assert(alignof(v<int, 6>) == 64);
template <class T> ALIGNED(16) T v<T, 7> = 1;
template <class T> extern ALIGNED(64) T v<T, 7>;
static_assert(alignof(v<int, 7>) == 64);
template <class T> extern T v<T, 8>;
template <class T> extern ALIGNED(64) T v<T, 8>;
static_assert(alignof(v<int, 8>) == 64);

// (An `aligned` after a definition without one is ignored with a warning, as
// for every entity: spec/sema.md 4.5.)

// A dependent operand on either.
template <class T> extern ALIGNED(sizeof(T) * 8) T v<T, 9>;
template <class T> ALIGNED(64) T v<T, 9> = 1;
static_assert(alignof(v<int, 9>) == 64);
template <class T> extern ALIGNED(8) T v<T, 10>;
template <class T> ALIGNED(sizeof(T) * 8) T v<T, 10> = 1;
static_assert(alignof(v<int, 10>) == 32);

// Too late: the specialization is formed already.
template <class T> extern T v<T, 11>;
int size = sizeof(v<int, 11>);
template <class T> ALIGNED(64) T v<T, 11> = 1;
static_assert(alignof(v<int, 11>) == alignof(int));
static_assert(alignof(v<short, 11>) == 64);

