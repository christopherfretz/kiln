//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:18 error "declaration of 'h' has a different language linkage"
//@ diag: 11:15 note "previous declaration is here"
//@ diag: 20:18 error "declaration of 'h' has a different language linkage"
//@ diag: 17:35 note "previous declaration is here"
// [dcl.link]/6: a friend declaration in `extern "C"` inherits the C++ language
// linkage that the block-scope declaration gave the function. The note names
// that one, not the friend, as in clang. WP-6270.
namespace a {
int f() { int h(int); return h(1); }
extern "C" { struct S { friend int h(int); }; }
extern "C" { int h(int); }
}  // namespace a

namespace b {
template <class T> int t(T) { int h(int); return h(1); }
template int t(int);
extern "C" { struct S { friend int h(int); }; }
extern "C" { int h(int) { return 1; } }
}  // namespace b
