//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang takes the declaration in the template for the C function of the inline namespace
//@ diag: 29:30 error "declaration of 'h' has a different language linkage"
//@ diag: 26:36 note "previous declaration is here"
//@ diag: 37:37 error "declaration of 'v' has a different language linkage"
//@ diag: 34:43 note "previous declaration is here"
//@ diag: 45:30 error "declaration of 'f' has a different language linkage"
//@ diag: 42:47 note "previous declaration is here"
//@ diag: 53:30 error "declaration of 'p' has a different language linkage"
//@ diag: 50:36 note "previous declaration is here"
//@ diag: 60:30 error "declaration of 'n' has a different language linkage"
//@ diag: 58:36 note "previous declaration is here"
// [dcl.link]/6: the block-scope declaration in the template of `a` declares `a::h`
// with C++ language linkage, and the one in `extern "C"` declares it again. Only
// kiln refuses it. The calls in u1, u2 and u4a where it is accepted:
//   clang 19, 22      h, h, h
//   GCC 14, 16.1      h, a::h, a::h
//   kiln before       h, a::h, h
// Before WP-6270 kiln took the inline namespace's `h` for the declaration in u4a.
// Without that `h` (namespace e) it refused the program too; clang and GCC accept
// it. With a plain function in place of the template clang refuses it as well: the
// twin, extern-c-in-inline-namespace-block-linkage-errors.cpp.
namespace a {
inline namespace i { extern "C" { int u1a() { int h(int); return h(1); } } }
template <class T> int u2(T) { int h(int); return h(1); }
template int u2(int);
inline namespace i { extern "C" { int h(int); } }
extern "C" { int u4a() { int h(int); return h(1); } }
}  // namespace a

namespace b {
inline namespace i { extern "C" { int u1b() { extern int v; return v; } } }
template <class T> int u2(T) { extern int v; return v; }
template int u2(int);
inline namespace i { extern "C" { extern int v; } }
extern "C" { int u4b() { extern int v; return v; } }
}  // namespace b

namespace c {
inline namespace i { extern "C" { int u1c() { int f(int); return f(1); } } }
struct M { template <class T> int u2(T) { int f(int); return f(1); } };
template int M::u2(int);
extern "C" { struct S { friend int f(int); }; }
extern "C" { int u4c() { int f(int); return f(1); } }
}  // namespace c

namespace d {
inline namespace i { extern "C" { int u1d() { int p(int); return p(1); } } }
template <class T> int u2(T) { int p(int); return p(1); }
template int u2(int);
inline namespace i { int p(int); }
extern "C" { int u4d() { int p(int); return p(1); } }
}  // namespace d

namespace e {
inline namespace i { extern "C" { int u1e() { int n(int); return n(1); } } }
template <class T> int u2(T) { int n(int); return n(1); }
template int u2(int);
extern "C" { int u4e() { int n(int); return n(1); } }
}  // namespace e
