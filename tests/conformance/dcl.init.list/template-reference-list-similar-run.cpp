// [dcl.init.list]/3.9 with [dcl.init.ref]/4 (CWG2352): `{{q}}` has no element that the
// reference is related to, so the reference binds to a temporary, also when `q` is of a
// similar type. In a template, a reference whose type does not depend on `T` has its list
// analyzed in the pattern, and instantiation puts the inner braces back (WP-6441). It must
// ask the relation that `{q}` binds by, or the list is read again as `{q}` (WP-6583).
//@ expect: run
//@ std: c++20
//@ stdout: 11111111 11
extern "C" int printf(const char *, ...);
int k;
struct A { int m; };
template <class> int copy() { int *q = nullptr; const int *const &r = {{q}}; q = &k; return r == nullptr; }
template <class> int direct() { int *q = nullptr; const int *const &r{{q}}; q = &k; return r == nullptr; }
template <class> int three() { int *q = nullptr; const int *const &r = {{{q}}}; q = &k; return r == nullptr; }
template <class> int statics() { static int *q = nullptr; static const int *const &r = {{q}}; q = &k; return r == nullptr; }
template <class> int member_pointer() { int A::*q = nullptr; const int A::*const &r = {{q}}; q = &A::m; return r == nullptr; }
template <class> int rvalue_ref() { int *q = nullptr; const int *const &&r = {{q}}; q = &k; return r == nullptr; }
template <class> int rvalue_ref_nonconst() { int *q = nullptr; const int *&&r = {{q}}; q = &k; return r == nullptr; }
// Similar through the `const` of the reference only: the bound is lost below it.
template <class> int unknown_bound() { static int a[3]; int (*q)[3] = nullptr; int (*const &r)[] = {{q}}; q = &a; return r == nullptr; }
// One level: the element itself.
template <class> int one_level() { int *q = nullptr; const int *const &r = {q}; q = &k; return r == &k; }
int same(const int *const &r, int **q) { return &r == q; }
template <class> int argument() { int *q = nullptr; return same({q}, &q); }
int main() {
  printf("%d%d%d%d%d%d%d%d %d%d\n", copy<int>(), direct<int>(), three<int>(), statics<int>(), member_pointer<int>(),
         rvalue_ref<int>(), rvalue_ref_nonconst<int>(), unknown_bound<int>(), one_level<int>(), argument<int>());
}
