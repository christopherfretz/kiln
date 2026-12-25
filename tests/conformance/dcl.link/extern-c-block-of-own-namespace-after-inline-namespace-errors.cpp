//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang defines a::h and a::v, other entities than the C ones
//@ diag: 15:5 error "redefinition of 'h'"
//@ diag: 13:39 note "previous definition is here"
//@ diag: 22:5 error "redefinition of 'v'"
//@ diag: 20:39 note "previous definition is here"
// [basic.def.odr]/1: the definitions of `a` are of the C entities that a block of
// `a` declared, and the inline namespace has defined them, whichever block came
// first. GCC refuses them too, in the assembler. WP-6270.
namespace a {
inline namespace i { extern "C" { int u1() { int h(int); return h(1); } } }
inline namespace i { extern "C" { int h(int) { return 1; } } }
extern "C" { int u2() { int h(int); return h(1); } }
int h(int) { return 2; }
}  // namespace a

namespace b {
inline namespace i { extern "C" { int u3() { extern int v; return v; } } }
inline namespace i { extern "C" { int v = 1; } }
extern "C" { int u4() { extern int v; return v; } }
int v = 2;
}  // namespace b
