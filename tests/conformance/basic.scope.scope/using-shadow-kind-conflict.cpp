// [namespace.udecl]/11, [basic.scope.scope]/4: a declaration of a scope
// that potentially conflicts with the target of a using-declarator of that
// scope is ill-formed. Against a variable, function, enumerator or class
// named by a using-declaration, a namespace, namespace alias or concept is
// clang's "redefinition of 'x' as different kind of symbol" noted at the
// using-declarator; a typedef-name too when the target declares no type
// (clang `MergeTypedefNameDecl`, also in a class and a block); a class
// template against a variable, function or enumerator, and a variable
// template against a class, are "declaration conflicts with target of using
// declaration already in scope" (clang `checkUsingShadowRedecl`; WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 56:38 error "redefinition of 'v' as different kind of symbol"
//@ diag: 56:25 note "previous definition is here"
//@ diag: 57:38 error "redefinition of 'f' as different kind of symbol"
//@ diag: 57:25 note "previous definition is here"
//@ diag: 58:38 error "redefinition of 'e' as different kind of symbol"
//@ diag: 58:25 note "previous definition is here"
//@ diag: 59:38 error "redefinition of 'C' as different kind of symbol"
//@ diag: 59:25 note "previous definition is here"
//@ diag: 60:40 error "redefinition of 'v' as different kind of symbol"
//@ diag: 60:25 note "previous definition is here"
//@ diag: 61:34 error "redefinition of 'f' as different kind of symbol"
//@ diag: 61:25 note "previous definition is here"
//@ diag: 62:40 error "redefinition of 'g' as different kind of symbol"
//@ diag: 62:25 note "previous definition is here"
//@ diag: 63:47 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 55:26 note "target of using declaration"
//@ diag: 63:25 note "using declaration"
//@ diag: 64:47 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 55:34 note "target of using declaration"
//@ diag: 64:25 note "using declaration"
//@ diag: 65:48 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 55:48 note "target of using declaration"
//@ diag: 65:26 note "using declaration"
//@ diag: 66:59 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 55:60 note "target of using declaration"
//@ diag: 66:26 note "using declaration"
//@ diag: 67:56 error "redefinition of 'v' as different kind of symbol"
//@ diag: 67:26 note "previous definition is here"
//@ diag: 68:56 error "redefinition of 'C' as different kind of symbol"
//@ diag: 68:26 note "previous definition is here"
//@ diag: 69:48 error "redefinition of 'f' as different kind of symbol"
//@ diag: 69:26 note "previous definition is here"
//@ diag: 70:37 error "redefinition of 'v' as different kind of symbol"
//@ diag: 70:22 note "previous definition is here"
//@ diag: 72:40 error "redefinition of 'm' as different kind of symbol"
//@ diag: 72:25 note "previous definition is here"
//@ diag: 72:61 error "redefinition of 'n' as different kind of symbol"
//@ diag: 72:52 note "previous definition is here"
//@ diag: 77:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 55:26 note "target of using declaration"
//@ diag: 77:26 note "using declaration"
namespace o { extern int v; void f(); enum E { e }; struct C {}; template <class T> void g(); }
namespace u1 { using o::v; namespace v {} }
namespace u2 { using o::f; namespace f = o; }
namespace u3 { using o::e; namespace e {} }
namespace u4 { using o::C; namespace C {} }
namespace u5 { using o::v; typedef int v; }
namespace u6 { using o::f; using f = int; }
namespace u7 { using o::g; typedef int g; }
namespace u8 { using o::v; template <class T> struct v; }
namespace u9 { using o::f; template <class T> struct f {}; }
namespace u10 { using o::e; template <class T> struct e; }
namespace u11 { using o::C; template <class T> extern int C; }
namespace u12 { using o::v; template <class T> concept v = true; }
namespace u13 { using o::C; template <class T> concept C = true; }
namespace u14 { using o::f; template <class T> using f = int; }
void b1() { using o::v; typedef int v; }
struct B { int m; void n(); };
struct D : B { using B::m; typedef int m; using B::n; using n = int; };

// Valid: a class beside a using-declared variable, function or
// enumerator ([basic.scope.scope]/4.2); the same entity again.
namespace ok1 { using o::v; struct v; using o::f; struct f {}; using o::e; struct e; }
namespace ok2 { using o::v; extern int v; using o::C; typedef o::C C; }
