// [namespace.udecl]/11, [basic.scope.scope]/4 and /6, [enum.udecl]/2: a
// using-declaration (or using-enum-declaration) whose target conflicts with
// a declaration of another kind in the same scope, and a namespace or
// namespace alias of a function template's name, are ill-formed in either
// order. GCC 14 and 16 reject every shape; clang 19 and 22 accept them.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ xfail(clang): clang 19 and 22 accept these conflicts; GCC 14 and 16 reject them
//@ diag: 48:40 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 46:26 note "target of using declaration"
//@ diag: 48:26 note "conflicting declaration"
//@ diag: 49:40 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 46:34 note "target of using declaration"
//@ diag: 49:26 note "conflicting declaration"
//@ diag: 50:57 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 46:26 note "target of using declaration"
//@ diag: 50:41 note "conflicting declaration"
//@ diag: 51:57 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 46:34 note "target of using declaration"
//@ diag: 51:41 note "conflicting declaration"
//@ diag: 52:42 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 47:20 note "target of using declaration"
//@ diag: 46:48 note "conflicting declaration"
//@ diag: 53:37 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 47:30 note "target of using declaration"
//@ diag: 46:26 note "conflicting declaration"
//@ diag: 54:44 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 46:26 note "target of using declaration"
//@ diag: 54:25 note "using declaration"
//@ diag: 55:50 error "redefinition of 'f' as different kind of symbol"
//@ diag: 46:34 note "previous definition is here"
//@ diag: 56:55 error "redefinition of 'n' as different kind of symbol"
//@ diag: 56:40 note "previous definition is here"
//@ diag: 57:71 error "redefinition of 'n' as different kind of symbol"
//@ diag: 57:56 note "previous definition is here"
//@ diag: 58:40 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 47:20 note "target of using declaration"
//@ diag: 46:48 note "conflicting declaration"
//@ diag: 59:35 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 47:30 note "target of using declaration"
//@ diag: 46:26 note "conflicting declaration"
//@ diag: 60:38 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 46:60 note "target of using declaration"
//@ diag: 60:26 note "conflicting declaration"
namespace o { extern int v; void f(); enum E { e }; struct C {}; }
namespace p { void e(); void v(); }
namespace k1 { namespace v {} using o::v; }
namespace k2 { namespace f {} using o::f; }
namespace k3 { namespace u {} namespace v = u; using o::v; }
namespace k4 { namespace u {} namespace f = u; using o::f; }
namespace k5 { using enum o::E; using p::e; }
namespace k6 { using o::v; using p::v; }
namespace k7 { using o::v; void g() { void v(); } }
namespace k8 { using o::f; void g() { extern int f; } }
namespace k9 { template <class T> void n(); namespace n {} }
namespace k10 { namespace u {} template <class T> void n(); namespace n = u; }
void k11() { using enum o::E; using p::e; }
void k12() { using o::v; using p::v; }
void k13() { typedef int C; using o::C; }
