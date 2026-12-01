// [enum.udecl]/2, [namespace.udecl]/11, [basic.scope.scope]/4: a
// using-enum-declaration introduces the enumerator names as if by
// using-declarations, so a namespace, namespace alias, typedef-name, class
// template or concept of an enumerator's name declared later in the scope
// (a reopening of the namespace included) conflicts with it. clang reports
// "redefinition of 'x' as different kind of symbol" noted at the enumeration
// name of the using-enum-declaration, or for a class template "declaration
// conflicts with target of using declaration already in scope". Reported
// by a tooling client (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:107 error "redefinition of 'v2' as different kind of symbol"
//@ diag: 25:75 note "previous definition is here"
//@ diag: 28:58 error "redefinition of 'a' as different kind of symbol"
//@ diag: 28:30 note "previous definition is here"
//@ diag: 29:45 error "redefinition of 'b' as different kind of symbol"
//@ diag: 29:30 note "previous definition is here"
//@ diag: 30:52 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 27:36 note "target of using declaration"
//@ diag: 30:30 note "using declaration"
//@ diag: 31:60 error "redefinition of 'd' as different kind of symbol"
//@ diag: 31:30 note "previous definition is here"
//@ diag: 32:41 error "redefinition of 'a' as different kind of symbol"
//@ diag: 32:26 note "previous definition is here"
namespace other { enum E { v2 = 1 }; } namespace acme { using enum other::E; } namespace acme { namespace v2 {} }

namespace o { enum class F { a, b, c, d }; }
namespace n1 { using enum o::F; namespace t {} namespace a = t; }
namespace n2 { using enum o::F; typedef int b; }
namespace n3 { using enum o::F; template <class T> struct c; }
namespace n4 { using enum o::F; template <class T> concept d = true; }
void f() { using enum o::F; typedef int a; }

// Valid: the enumerators beside a class of the name, a namespace of
// another name, and the names used.
namespace ok { using enum o::F; struct a; namespace e {} int g() { return (int)b; } }
