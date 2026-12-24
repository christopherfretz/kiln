// A dependent `constructor` priority in the AST dump: `dependent` on the
// template, the value on the specialization (clang 19 rejects one; WP-4505).
//@ requires: clang>=22
//@ expect: ast
//@ args: --target=x86_64-unknown-linux-gnu
//@ skip(clang): the clang-ast normalizer does not map declaration attributes yet (checked by hand against clang 22 `-ast-dump`)
template <int N> __attribute__((constructor(N))) void f() {}
template void f<300>();
