// `alignas` in a friend declaration of a class template is compared with the
// other declarations' like any redeclaration's. clang 22 and 19 reject it in
// this place altogether, g++ ignores it. spec/sema-templates.md "Attributes of
// a specialization" (WP-5800).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang rejects an attribute list there
//@ diag: 13:27 error "redeclaration has different alignment requirement (16 vs 64)"
//@ diag: 19:29 error "'alignas' must be specified on definition if it is specified on any declaration"
//@ diag: 27:10 error "redeclaration has different alignment requirement (16 vs 64)"
template <class T> struct alignas(16) S;
struct F { template <class T> friend struct alignas(64) S; };
template <class T> struct alignas(16) S { char c; };
int s = sizeof(S<int>);
// A friend template of a templated class: compared too.
template <class U> struct Outer {
  template <class T> struct S;
  template <class T> friend struct alignas(64) S;
  template <class T> struct S { char c; };
};
int o = sizeof(Outer<int>::S<int>);
// A member class of a class template, defined in its class. clang rejects the
// friend for its attribute list (WP-5835), not for the alignment.
template <class U> struct Around {
  struct alignas(16) S;
  friend struct alignas(64) S;
  struct alignas(16) S { char c; };
};
int a = sizeof(Around<int>::S);
