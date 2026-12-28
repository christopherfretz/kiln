// GNU `aligned` on two friend declarations of a class template, `aligned(128)`
// first: the earlier one counts, as in g++ 13, 14 and 16.1, so units that see
// them in different orders disagree, and the one dropped is reported.
// clang drops both without a message. The other order:
// template-redecl-friend-aligned-order-diag.cpp. docs/status/deviations.md,
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ strict-diags
//@ skip(clang): clang 19 and 22 give a class at namespace scope neither
//@ diag: 20:61 warning "attribute 'aligned' is already applied with different arguments"
//@ diag: 18:61 note "previous attribute is here"
//@ diag: 26:51 warning "attribute 'aligned' is already applied with different arguments"
//@ diag: 25:44 note "previous attribute is here"
template <class T> struct S;
// The same value twice is not reported.
struct F0 { template <class T> friend struct __attribute__((aligned(128))) S; };
struct F1 { template <class T> friend struct __attribute__((aligned(128))) S; };
struct F2 { template <class T> friend struct __attribute__((aligned(64))) S; };
template <class T> struct S { char c; T i; };
static_assert(sizeof(S<int>) == 128 && alignof(S<int>) == 128);
// A plain declaration first, in a class.
struct Outer {
  template <class T> struct __attribute__((aligned(128))) M;
  template <class T> friend struct __attribute__((aligned(64))) M;
  template <class T> struct M { char c; T i; };
};
static_assert(sizeof(Outer::M<int>) == 128 && alignof(Outer::M<int>) == 128);
