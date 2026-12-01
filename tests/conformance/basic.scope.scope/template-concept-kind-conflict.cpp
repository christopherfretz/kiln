// [basic.scope.scope]/4 and /6, [basic.def.odr]/1, [temp.concept]/1: a function
// template, variable template or concept and a declaration of another kind
// of the same name in one namespace scope potentially conflict, in either
// order. A variable template is no variable, so a class of the name
// conflicts with it ([basic.scope.scope]/4.2 exempts variables, functions
// and function templates only). A concept redeclared is clang's
// "redefinition", or "with different template parameters or requirements"
// when its head or constraint-expression differs (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 67:55 error "redefinition of 'n' as different kind of symbol"
//@ diag: 67:26 note "previous definition is here"
//@ diag: 68:72 error "redefinition of 'n' as different kind of symbol"
//@ diag: 68:41 note "previous definition is here"
//@ diag: 69:54 error "redefinition of 'n' as different kind of symbol"
//@ diag: 69:27 note "previous definition is here"
//@ diag: 70:54 error "redefinition of 'n' as different kind of symbol"
//@ diag: 70:25 note "previous definition is here"
//@ diag: 71:55 error "redefinition of 'n' as different kind of symbol"
//@ diag: 71:28 note "previous definition is here"
//@ diag: 72:77 error "redefinition of 'n' as different kind of symbol"
//@ diag: 72:43 note "previous definition is here"
//@ diag: 73:61 error "redefinition of 'n' as different kind of symbol"
//@ diag: 73:26 note "previous definition is here"
//@ diag: 74:60 error "redefinition of 'n' as different kind of symbol"
//@ diag: 74:27 note "previous definition is here"
//@ diag: 75:56 error "redefinition of 'n' as different kind of symbol"
//@ diag: 75:21 note "previous definition is here"
//@ diag: 76:57 error "redefinition of 'n' as different kind of symbol"
//@ diag: 76:24 note "previous definition is here"
//@ diag: 77:61 error "redefinition of 'n' as different kind of symbol"
//@ diag: 77:22 note "previous definition is here"
//@ diag: 78:61 error "redefinition of 'n' as different kind of symbol"
//@ diag: 78:26 note "previous definition is here"
//@ diag: 79:62 error "redefinition of 'n' as different kind of symbol"
//@ diag: 79:23 note "previous definition is here"
//@ diag: 80:84 error "redefinition of 'n' as different kind of symbol"
//@ diag: 80:44 note "previous definition is here"
//@ diag: 81:59 error "redefinition of 'n' as different kind of symbol"
//@ diag: 81:27 note "previous definition is here"
//@ diag: 82:58 error "redefinition of 'n' as different kind of symbol"
//@ diag: 82:28 note "previous definition is here"
//@ diag: 83:54 error "redefinition of 'n' as different kind of symbol"
//@ diag: 83:22 note "previous definition is here"
//@ diag: 84:57 error "redefinition of 'n' as different kind of symbol"
//@ diag: 84:24 note "previous definition is here"
//@ diag: 85:58 error "redefinition of 'n' as different kind of symbol"
//@ diag: 85:26 note "previous definition is here"
//@ diag: 86:59 error "redefinition of 'n' as different kind of symbol"
//@ diag: 86:29 note "previous definition is here"
//@ diag: 87:73 error "redefinition of 'n' as different kind of symbol"
//@ diag: 87:43 note "previous definition is here"
//@ diag: 88:73 error "redefinition of 'n' as different kind of symbol"
//@ diag: 88:41 note "previous definition is here"
//@ diag: 89:77 error "redefinition of 'n' as different kind of symbol"
//@ diag: 89:47 note "previous definition is here"
//@ diag: 90:65 error "redefinition of 'x' as different kind of symbol"
//@ diag: 90:35 note "previous definition is here"
//@ diag: 91:81 error "redefinition of 'n'"
//@ diag: 91:44 note "previous definition is here"
//@ diag: 92:81 error "redefinition of concept 'n' with different template parameters or requirements"
//@ diag: 92:44 note "previous definition is here"
//@ diag: 93:90 error "redefinition of concept 'n' with different template parameters or requirements"
//@ diag: 93:53 note "previous definition is here"
namespace other { enum E { x }; }
namespace t1 { namespace n {} template <class T> void n(); }
namespace t2 { namespace u {} namespace n = u; template <class T> void n(); }
namespace t3 { extern int n; template <class T> void n(); }
namespace t4 { enum E { n }; template <class T> void n(); }
namespace t5 { typedef int n; template <class T> void n(); }
namespace t6 { template <class T> concept n = true; template <class T> void n(); }
namespace t7 { namespace n {} template <class T> extern int n; }
namespace t8 { extern int n; template <class T> extern int n; }
namespace t9 { void n(); template <class T> extern int n; }
namespace t10 { struct n; template <class T> extern int n; }
namespace t11 { enum n : int; template <class T> extern int n; }
namespace t12 { enum E { n }; template <class T> extern int n; }
namespace t13 { using n = int; template <class T> extern int n; }
namespace t14 { template <class T> concept n = true; template <class T> extern int n; }
namespace t15 { namespace n {} template <class T> concept n = true; }
namespace t16 { extern int n; template <class T> concept n = true; }
namespace t17 { void n(); template <class T> concept n = true; }
namespace t18 { struct n {}; template <class T> concept n = true; }
namespace t19 { enum E { n }; template <class T> concept n = true; }
namespace t20 { typedef int n; template <class T> concept n = true; }
namespace t21 { template <class T> struct n; template <class T> concept n = true; }
namespace t22 { template <class T> void n(); template <class T> concept n = true; }
namespace t23 { template <class T> extern int n; template <class T> concept n = true; }
namespace t24 { using enum other::E; template <class T> concept x = true; }
namespace t25 { template <class T> concept n = true; template <class T> concept n = true; }
namespace t26 { template <class T> concept n = true; template <class T> concept n = false; }
namespace t27 { template <class T, class U> concept n = true; template <class T> concept n = true; }
static_assert(t25::n<int>);

// Valid: a function template overloads functions and hides nothing; a
// class beside a function template; a variable template redeclared.
namespace ok1 { void n(); template <class T> void n(T); struct m; template <class T> void m(); }
namespace ok2 { template <class T> extern int n; template <class T> int n = 1; }
namespace ok3 { template <class T> concept n = true; }
namespace ok4 { template <class T> concept n = false; static_assert(!n<int> && ok3::n<int>); }
