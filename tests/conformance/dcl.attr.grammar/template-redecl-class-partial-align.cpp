// [temp.spec.partial.general], [dcl.align]: a partial specialization of a
// class template has its definition's alignment only, also where an earlier
// declaration asks for a stricter one, unlike a partial specialization of a
// variable template (template-redecl-var-partial-align.cpp).
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++17
#define ALIGNED(n) __attribute__((aligned(n)))
template <class T, int N> struct S;
template <class T> struct ALIGNED(32) S<T, 1>;
template <class T> struct ALIGNED(64) S<T, 1> { char c; };
static_assert(sizeof(S<int, 1>) == 64 && alignof(S<int, 1>) == 64);
template <class T> struct ALIGNED(64) S<T, 2>;
template <class T> struct ALIGNED(32) S<T, 2> { char c; };
static_assert(sizeof(S<int, 2>) == 32 && alignof(S<int, 2>) == 32);
template <class T> struct ALIGNED(64) S<T, 3>;
template <class T> struct S<T, 3> { char c; };
static_assert(sizeof(S<int, 3>) == 1 && alignof(S<int, 3>) == 1);
template <class T> struct S<T, 4>;
template <class T> struct alignas(64) S<T, 4> { char c; };
static_assert(sizeof(S<int, 4>) == 64 && alignof(S<int, 4>) == 64);
template <class T> struct alignas(64) S<T, 5>;
template <class T> struct S<T, 5> { char c; };
static_assert(sizeof(S<int, 5>) == 1 && alignof(S<int, 5>) == 1);
