//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang accepts all of them, and rejects them where `t` is no template
//@ diag: 17:18 error "declaration of 'h' has a different language linkage"
//@ diag: 14:35 note "previous declaration is here"
//@ diag: 25:18 error "declaration of 'h' has a different language linkage"
//@ diag: 22:46 note "previous declaration is here"
// [dcl.link]/6: the block-scope declaration in the template declares a function
// of the enclosing namespace with C++ language linkage. A friend declaration in
// `extern "C"` redeclares it, and so does the namespace's own, whose C language
// linkage differs. GCC rejects them too. WP-6270.
namespace a {
inline namespace i { int u1() { int h(int); return h(1); } int h(int); }
template <class T> int t(T) { int h(int); return h(1); }
template int t(int);
extern "C" { struct S { friend int h(int); }; }
extern "C" { int h(int); }
}  // namespace a

namespace b {
inline namespace i { int u2() { int h(int); return h(1); } int h(int) { return 3; } }
struct M { template <class T> int t(T) { int h(int); return h(1); } };
template int M::t(int);
extern "C" { struct S { friend int h(int); }; }
extern "C" { int h(int) { return 5; } }
}  // namespace b
