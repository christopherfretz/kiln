// [basic.link]/11, [except.spec]/3, [dcl.constexpr]/1,
// [dcl.fct.default]/4: a friend declaration after a block-scope declaration of
// the same function shall agree with it, as after a namespace-scope one.
// WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 31:64 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 31:31 note "previous declaration is here"
//@ diag: 32:83 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 32:99 note "in instantiation of template class 'r2::S<int>' requested here"
//@ diag: 32:31 note "previous declaration is here"
//@ diag: 33:71 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 33:31 note "previous declaration is here"
//@ diag: 34:78 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 34:42 note "previous declaration is here"
//@ diag: 35:109 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 35:50 note "previous declaration is here"
//@ diag: 36:68 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 36:34 note "previous declaration is here"
//@ diag: 37:63 error "exception specification in declaration does not match previous declaration"
//@ diag: 37:31 note "previous declaration is here"
//@ diag: 38:72 error "'h' is missing exception specification 'noexcept'"
//@ diag: 38:31 note "previous declaration is here"
//@ diag: 39:73 error "constexpr declaration of 'h' follows non-constexpr declaration"
//@ diag: 39:31 note "previous declaration is here"
//@ diag: 40:73 error "consteval declaration of 'h' follows non-constexpr declaration"
//@ diag: 40:31 note "previous declaration is here"
//@ diag: 41:67 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 41:31 note "previous declaration is here"
namespace r1 { void f() { int h(int); } struct S { friend long h(int); }; }
namespace r2 { void f() { int h(int); } template <class T> struct S { friend long h(T); }; S<int> s; }
namespace r3 { void f() { int h(int); } } struct S3 { friend long r3::h(int); };
namespace r4 { struct M { void f() { int h(int); } }; struct S { friend long h(int); }; }
namespace r5 { template <class T> auto f() { int h(T); return 1; } int x = f<int>(); struct S { friend long h(int); }; }
namespace r6 { auto l = [] { int h(int); }; struct S { friend long h(int); }; }
namespace e1 { void f() { int h(int); } struct S { friend int h(int) noexcept; }; }
namespace e2 { void f() { int h(int) noexcept; } struct S { friend int h(int); }; }
namespace c1 { void f() { int h(int); } struct S { friend constexpr int h(int) { return 1; } }; }
namespace c2 { void f() { int h(int); } struct S { friend consteval int h(int) { return 1; } }; }
namespace d1 { void f() { int h(int = 1); } struct S { friend int h(int = 2) { return 1; } }; }
