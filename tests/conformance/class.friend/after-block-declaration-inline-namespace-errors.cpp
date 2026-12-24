// [basic.lookup.qual.general], [basic.scope.scope]/4: after a friend or a
// definition of a function (variable) that a block of an inline namespace
// declared, the enclosing namespace's own function is a second one, so a name
// that finds both is ambiguous; a declaration in the inline namespace itself is
// a redeclaration. The notes at the friends' lines name the friend, clang's the
// block-scope declaration. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 33:10 error "call to 'h' is ambiguous"
//@ diag: 30:8 note "candidate function"
//@ diag: 32:19 note "candidate function"
//@ diag: 34:13 error "reference to 'x' is ambiguous"
//@ diag: 31:8 note "candidate found by name lookup is 'a::i::x'"
//@ diag: 32:38 note "candidate found by name lookup is 'a::x'"
//@ diag: 39:10 error "call to 'h' is ambiguous"
//@ diag: 37 note "candidate function"
//@ diag: 38:19 note "candidate function"
//@ diag: 40:41 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 37 note "previous declaration is here"
//@ diag: 41:45 error "redefinition of 'k'"
//@ diag: 37 note "previous definition is here"
//@ diag: 45:10 error "call to 'h' is ambiguous"
//@ diag: 43 note "candidate function"
//@ diag: 44:29 note "candidate function"
//@ diag: 46:41 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 43 note "previous declaration is here"
struct A {};
namespace a { inline namespace i { void f() { int h(int); extern int x; } } }
int a::h(int) { return 3; }
int a::x = 3;
namespace a { int h(int); extern int x; }
int a1 = ::a::h(1);
int a2 = a::x;
int a3 = a::i::h(1) + a::i::x;

namespace b { inline namespace i { void f() { int h(A); int k(A); } } struct S : A { friend int b::h(A); friend int b::k(A); }; }
namespace b { int h(A); }
int b1 = h(b::S());
namespace b { inline namespace i { long h(A); } }
namespace b { inline namespace i { enum E { k }; } }

namespace c { inline namespace i { void f() { int h(A); int k(A); } } template <class T> struct S : A { friend int c::h(A); friend int c::k(A); }; }
namespace c { S<int> s; int h(A); }
int c1 = h(c::s);
namespace c { inline namespace i { long k(A); } }
