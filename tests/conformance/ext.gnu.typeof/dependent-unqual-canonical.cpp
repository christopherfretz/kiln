// Dependent __typeof_unqual__(T) has its own canonical dependent node
// distinct from T, so expressions profiling T vs __typeof_unqual__(T)
// do not merge and function templates differing only there are distinct
// overloads, while plain __typeof__(T) still canonicalizes to T.
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang 19 canonicalizes dependent __typeof_unqual__(T) to T
template <class T> struct gb { using t = _BitInt(8 + __is_same(T, int)); };
static_assert(__is_same(gb<const int>::t, _BitInt(8)));

template <class T> using U = __typeof_unqual__(T);
template <class T> struct ga { using t = _BitInt(8 + __is_same(U<T>, int)); };
static_assert(__is_same(ga<const int>::t, _BitInt(9)));
static_assert(__is_same(gb<_Atomic int>::t, _BitInt(8)));
static_assert(__is_same(ga<_Atomic int>::t, _BitInt(9)));
static_assert(__is_same(gb<__attribute__((address_space(1))) int>::t, _BitInt(8)));
static_assert(__is_same(ga<__attribute__((address_space(1))) int>::t, _BitInt(9)));

// Two function templates differing only in __typeof_unqual__(T) vs T are
// distinct overloads, not redeclarations.
template <class T> constexpr int ov(U<T> *) { return 1; }
template <class T> constexpr int ov(T *) { return 2; }
constexpr int ci_val = 0;
int i_val = 0;
static_assert(ov<const int>(&i_val) == 1);
static_assert(ov<const int>(&ci_val) == 2);

// Plain __typeof__(T) still canonicalizes to T (redeclaration, not overload).
template <class T> using S = __typeof__(T);
template <class T> constexpr int same_ov(S<T> *);
template <class T> constexpr int same_ov(T *) { return 42; }
static_assert(same_ov<const int>(&ci_val) == 42);
