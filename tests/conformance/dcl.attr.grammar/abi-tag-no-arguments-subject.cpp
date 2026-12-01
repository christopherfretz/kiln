// [dcl.attr.grammar]/4 (GNU extension): `abi_tag` with no arguments is
// counted after its subject is known, as clang's `handleAbiTagAttr`
// does: valid on an inline namespace (spec/abi.md §8.15), "takes at least
// 1 argument" on a function, class, variable or parameter (WP-3844).
// Verified against clang 19 and 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:16 error "'abi_tag' attribute takes at least 1 argument"
//@ diag: 14:23 error "'__abi_tag__' attribute takes at least 1 argument"
//@ diag: 15:23 error "'abi_tag' attribute takes at least 1 argument"
//@ diag: 16:28 error "'abi_tag' attribute takes at least 1 argument"
inline namespace N __attribute__((abi_tag)) { struct S0 {}; }
__attribute__((abi_tag)) void f1();
struct __attribute__((__abi_tag__)) S2 {};
int v3 __attribute__((abi_tag));
void f4(int __attribute__((abi_tag)) x);
