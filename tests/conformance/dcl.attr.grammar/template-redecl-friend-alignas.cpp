// `alignas` in a friend declaration of a class template is compared with the
// other declarations' like any redeclaration's. clang 22 and 19 reject it in
// this place altogether, g++ ignores it. spec/sema-templates.md "Attributes of
// a specialization" (WP-5800).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang rejects an attribute list there
//@ diag: 11:27 error "redeclaration has different alignment requirement (16 vs 64)"
template <class T> struct alignas(16) S;
struct F { template <class T> friend struct alignas(64) S; };
template <class T> struct alignas(16) S { char c; };
int s = sizeof(S<int>);
