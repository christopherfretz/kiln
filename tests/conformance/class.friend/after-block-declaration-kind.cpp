// [basic.scope.scope]/3 and /4, [basic.link]/8: a class template, concept or
// variable template conflicts with a function that a block-scope declaration
// declared in its scope, also when a hidden friend has redeclared the function
// since. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 32:99 error "redefinition of 'h' as different kind of symbol"
//@ diag: 32:31 note "previous definition is here"
//@ diag: 33:101 error "redefinition of 'h' as different kind of symbol"
//@ diag: 33:31 note "previous definition is here"
//@ diag: 34:97 error "redefinition of 'h' as different kind of symbol"
//@ diag: 34:31 note "previous definition is here"
//@ diag: 35:112 error "redefinition of 'h' as different kind of symbol"
//@ diag: 35:31 note "previous definition is here"
//@ diag: 36:114 error "redefinition of 'h' as different kind of symbol"
//@ diag: 36:31 note "previous definition is here"
//@ diag: 37:110 error "redefinition of 'h' as different kind of symbol"
//@ diag: 37:31 note "previous definition is here"
//@ diag: 38:126 error "redefinition of 'h' as different kind of symbol"
//@ diag: 38:31 note "previous definition is here"
//@ diag: 39:128 error "redefinition of 'h' as different kind of symbol"
//@ diag: 39:31 note "previous definition is here"
//@ diag: 40:124 error "redefinition of 'h' as different kind of symbol"
//@ diag: 40:31 note "previous definition is here"
//@ diag: 41:103 error "redefinition of 'h' as different kind of symbol"
//@ diag: 41:31 note "previous definition is here"
//@ diag: 42:105 error "redefinition of 'h' as different kind of symbol"
//@ diag: 42:31 note "previous definition is here"
//@ diag: 43:101 error "redefinition of 'h' as different kind of symbol"
//@ diag: 43:31 note "previous definition is here"
namespace f1 { void f() { int h(int); } struct S { friend int h(int); }; template <class T> class h; }
namespace f2 { void f() { int h(int); } struct S { friend int h(int); }; template <class T> concept h = true; }
namespace f3 { void f() { int h(int); } struct S { friend int h(int); }; template <class T> int h = 1; }
namespace d1 { void f() { int h(int); } struct S { friend int h(int) { return 1; } }; template <class T> class h; }
namespace d2 { void f() { int h(int); } struct S { friend int h(int) { return 1; } }; template <class T> concept h = true; }
namespace d3 { void f() { int h(int); } struct S { friend int h(int) { return 1; } }; template <class T> int h = 1; }
namespace i1 { void f() { int h(int); } template <class T> struct S { friend int h(T); }; S<int> s; template <class T> class h; }
namespace i2 { void f() { int h(int); } template <class T> struct S { friend int h(T); }; S<int> s; template <class T> concept h = true; }
namespace i3 { void f() { int h(int); } template <class T> struct S { friend int h(T); }; S<int> s; template <class T> int h = 1; }
namespace q1 { void f() { int h(int); } struct S { friend int q1::h(int); }; template <class T> class h; }
namespace q2 { void f() { int h(int); } struct S { friend int q2::h(int); }; template <class T> concept h = true; }
namespace q3 { void f() { int h(int); } struct S { friend int q3::h(int); }; template <class T> int h = 1; }
