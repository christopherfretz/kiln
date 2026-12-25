//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:30 error "declaration of 'h' has a different language linkage"
//@ diag: 20:19 note "previous declaration is here"
//@ diag: 29:37 error "declaration of 'v' has a different language linkage"
//@ diag: 27:26 note "previous declaration is here"
//@ diag: 36:30 error "declaration of 'f' has a different language linkage"
//@ diag: 34:19 note "previous declaration is here"
//@ diag: 43:30 error "declaration of 'p' has a different language linkage"
//@ diag: 41:19 note "previous declaration is here"
//@ diag: 49:30 error "declaration of 'n' has a different language linkage"
//@ diag: 48:19 note "previous declaration is here"
// [dcl.link]/6: the block-scope declaration in the plain function u2 declares
// `a::h` with C++ language linkage, and the one in `extern "C"` declares it again.
// clang 19 and 22 refuse all five alike, GCC 14 and 16.1 accept them. The twin with
// a template in place of u2, which clang accepts, is
// extern-c-in-inline-namespace-block-template-linkage-errors.cpp. WP-6270.
namespace a {
inline namespace i { extern "C" { int u1a() { int h(int); return h(1); } } }
int u2(int) { int h(int); return h(1); }
inline namespace i { extern "C" { int h(int); } }
extern "C" { int u4a() { int h(int); return h(1); } }
}  // namespace a

namespace b {
inline namespace i { extern "C" { int u1b() { extern int v; return v; } } }
int u2(int) { extern int v; return v; }
inline namespace i { extern "C" { extern int v; } }
extern "C" { int u4b() { extern int v; return v; } }
}  // namespace b

namespace c {
inline namespace i { extern "C" { int u1c() { int f(int); return f(1); } } }
int u2(int) { int f(int); return f(1); }
extern "C" { struct S { friend int f(int); }; }
extern "C" { int u4c() { int f(int); return f(1); } }
}  // namespace c

namespace d {
inline namespace i { extern "C" { int u1d() { int p(int); return p(1); } } }
int u2(int) { int p(int); return p(1); }
inline namespace i { int p(int); }
extern "C" { int u4d() { int p(int); return p(1); } }
}  // namespace d

namespace e {
inline namespace i { extern "C" { int u1e() { int n(int); return n(1); } } }
int u2(int) { int n(int); return n(1); }
extern "C" { int u4e() { int n(int); return n(1); } }
}  // namespace e
