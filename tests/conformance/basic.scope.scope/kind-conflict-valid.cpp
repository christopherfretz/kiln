// Valid controls for the name-kind conflict rules of [basic.scope.scope]/4
// (a tag name and a non-tag name may share a scope, functions and function
// templates overload), [dcl.meaning.general]/3 (a block-scope extern
// redeclares the namespace member), [namespace.udecl]/11 (a using-declaration
// and a declaration of the same entity or an overload coexist) and
// [namespace.def.general]/7 (members of an inline namespace and their
// nested namespaces are found unambiguously through the parent).
//@ expect: compile-ok
//@ strict-diags
namespace o { extern int v; void f(); enum E { e }; struct C {}; template <class T> void tf(T); }
namespace t1 { struct S; int S; }
namespace t2 { struct S; void S(); }
namespace t3 { struct S {}; enum { S2 }; enum class K { S }; }
namespace t4 { struct S {}; template <class T> void S(T); }
namespace t5 { void f(int); template <class T> void f(T); }
namespace t6 { template <class T> void f(T); void f(int); }
namespace t7 { extern int v; void g() { extern int v; v = 1; } }
namespace t8 { void f(); void g() { void f(); f(); } }
namespace t9 { using enum o::E; int x = e; }
namespace t10 { using o::f; void f(int); }
namespace t11 { using o::tf; template <class T> void tf(T, T); }
namespace t13 { using o::C; typedef o::C C; }
namespace t14 { inline namespace v1 { int g(); } inline namespace v1 { int h(); } int u() { return g() + h(); } }
namespace t15 { inline namespace v1 { namespace a { int g(); } } int u() { return a::g(); } }
namespace t16 { namespace a { int g(); } inline namespace v1 {} namespace a { int h(); } int u() { return a::g() + a::h(); } }
namespace t17 { namespace a {} namespace b = a; namespace b = a; }
namespace t18 { template <class T> concept K = true; template <class T> concept K2 = K<T>; }
void t19() { extern int x; extern int x; }
namespace t20 { void g() { extern int w; } extern int w; }
namespace t21 { void g() { int n; { namespace q = o; } } namespace n {} }
