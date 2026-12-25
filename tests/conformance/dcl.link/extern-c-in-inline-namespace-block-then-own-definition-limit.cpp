//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): valid; clang and GCC call `a::h`, and `g` returns 2
//@ diag: 14:5 error "redefinition of 'h'"
//@ diag: 12:40 note "previous definition is here"
//@ diag: 20:5 error "redefinition of 'v'"
//@ diag: 18:26 note "previous definition is here"
// [dcl.meaning.general]/3.5: the block-scope declaration names `a::h`, not the
// inline namespace's function. That kiln takes the latter, and so refuses the
// definition of `a::h`, is a limit that WP-6316 is to cure
// (docs/status/deviations.md). WP-6270.
namespace a { inline namespace i { int h(int) { return 5; } }
int g() { int h(int); return h(1); }
int h(int) { return 2; }
}

namespace b {
inline namespace i { int v = 5; }
int g() { extern int v; return v; }
int v = 2;
}
