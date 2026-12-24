// [dcl.link]/2, [namespace.udir]/6: in an out-of-line member of a class
// declared inside a linkage specification, a type or variable of the block and
// one of the same name from a using-directive's namespace are ambiguous
// (WP-5997: the block's was taken silently).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 28:14 error "reference to 'X' is ambiguous"
//@ diag: 22:8 note "candidate found by name lookup is 'X'"
//@ diag: 17:8 note "candidate found by name lookup is 'M::X'"
//@ diag: 29:21 error "reference to 'v' is ambiguous"
//@ diag: 23:15 note "candidate found by name lookup is 'v'"
//@ diag: 18:15 note "candidate found by name lookup is 'M::v'"
//@ diag: 30:14 error "reference to 'Y' is ambiguous"
//@ diag: 25:44 note "candidate found by name lookup is 'Y'"
//@ diag: 26:22 note "candidate found by name lookup is 'M::Y'"
namespace M {
struct X {};
constexpr int v = 2;
}
extern "C++" {
struct S { int f(); int h(); };
struct X {};
constexpr int v = 1;
}
extern "C" { struct C { int f(); }; struct Y { int i; }; }
namespace M { struct Y {}; }
using namespace M;
int S::f() { X *x; return 0; }
int S::h() { return v; }
int C::f() { Y *y; return 0; }
