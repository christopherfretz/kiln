// [dcl.meaning.general]/3, [basic.scope.scope]/4 and /6, [basic.link]/11:
// a block-scope `extern` variable or function declaration has the innermost
// enclosing namespace as its target scope, so it conflicts with a namespace,
// namespace alias, enumerator, typedef-name, class, variable or alias
// template or concept of that name declared there, in either order (clang's
// redeclaration lookup finds block-scope externs: "redefinition of 'x' as
// different kind of symbol"; an enumerator is a plain "redefinition").
// A function template overloads a block-scope function declaration.
// Reported by a tooling client (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 48:41 error "redefinition of 'acme' as different kind of symbol"
//@ diag: 48:23 note "previous definition is here"
//@ diag: 50:53 error "redefinition of 'n' as different kind of symbol"
//@ diag: 50:26 note "previous definition is here"
//@ diag: 51:49 error "redefinition of 'n' as different kind of symbol"
//@ diag: 51:32 note "previous definition is here"
//@ diag: 53:68 error "redefinition of 'n' as different kind of symbol"
//@ diag: 53:38 note "previous definition is here"
//@ diag: 54:52 error "redefinition of 'n' as different kind of symbol"
//@ diag: 54:25 note "previous definition is here"
//@ diag: 55:48 error "redefinition of 'n'"
//@ diag: 55:32 note "previous definition is here"
//@ diag: 56:55 error "redefinition of 'n' as different kind of symbol"
//@ diag: 56:38 note "previous definition is here"
//@ diag: 57:45 error "redefinition of 'n' as different kind of symbol"
//@ diag: 57:32 note "previous definition is here"
//@ diag: 58:67 error "redefinition of 'n' as different kind of symbol"
//@ diag: 58:42 note "previous definition is here"
//@ diag: 59:66 error "redefinition of 'n' as different kind of symbol"
//@ diag: 59:33 note "previous definition is here"
//@ diag: 60:66 error "redefinition of 'n' as different kind of symbol"
//@ diag: 60:47 note "previous definition is here"
//@ diag: 61:74 error "redefinition of 'n' as different kind of symbol"
//@ diag: 61:39 note "previous definition is here"
//@ diag: 62:68 error "redefinition of 'n' as different kind of symbol"
//@ diag: 62:41 note "previous definition is here"
//@ diag: 63:68 error "redefinition of 'n' as different kind of symbol"
//@ diag: 63:39 note "previous definition is here"
//@ diag: 64:70 error "redefinition of 'n' as different kind of symbol"
//@ diag: 64:44 note "previous definition is here"
//@ diag: 65:67 error "redefinition of 'n' as different kind of symbol"
//@ diag: 65:33 note "previous definition is here"
//@ diag: 66:73 error "redefinition of 'n' as different kind of symbol"
//@ diag: 66:36 note "previous definition is here"
//@ diag: 67:59 error "redefinition of 'n' as different kind of symbol"
//@ diag: 67:33 note "previous definition is here"
void g() { extern int acme; } namespace acme {}

namespace a1 { namespace n {} void f() { extern int n; } }
namespace a2 { void f() { void n(); } namespace n {} }
namespace a3 { namespace t {} namespace n = t; void f() { void n(); } }
namespace a4 { void f() { extern int n; } namespace t {} namespace n = t; }
namespace a5 { enum E { n }; void f() { extern int n; } }
namespace a6 { void f() { void n(); } enum E { n }; }
namespace a7 { void f() { extern int n; } typedef int n; }
namespace a8 { void f() { void n(); } using n = int; }
namespace a9 { template <class T> struct n; void f() { extern int n; } }
namespace a10 { void f() { void n(); } template <class T> struct n; }
namespace a11 { template <class T> extern int n; void f() { void n(); } }
namespace a12 { void f() { extern int n; } template <class T> extern int n; }
namespace a13 { template <class T> void n(); void f() { extern int n; } }
namespace a14 { void f() { extern int n; } template <class T> void n(); }
namespace a15 { template <class T> concept n = true; void f() { void n(); } }
namespace a16 { void f() { void n(); } template <class T> concept n = true; }
namespace a17 { template <class T> using n = int; void f() { extern int n; } }
namespace a18 { void f() { void n(); } template <class T> using n = int; }

// Valid: the same entity, a function template overloading the block
// function, a class beside it ([basic.scope.scope]/4.2), another name.
namespace ok1 { void f() { extern int n; } extern int n; int n = 1; }
namespace ok2 { void f() { void n(); } template <class T> void n(T); void n() {} }
namespace ok3 { void f() { extern int n; void m(); } struct n {}; struct m; }
namespace ok4 { void f() { extern int n; } namespace m {} }
