// WP-4615: an explicit declaration looks up the unqualified name in its inline set.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 33:16 error "reference to 'vt' is ambiguous"
//@ diag: 31:21 note "candidate found by name lookup is 'Vars::vt'"
//@ diag: 32:42 note "candidate found by name lookup is 'Vars::I::vt'"
//@ diag: 38:19 error "reference to 'C' is ambiguous"
//@ diag: 36:26 note "candidate found by name lookup is 'Classes::C'"
//@ diag: 37:47 note "candidate found by name lookup is 'Classes::I::C'"
//@ diag: 43:16 error "reference to 'key' is ambiguous"
//@ diag: 41:21 note "candidate found by name lookup is 'VarAndFunction::key'"
//@ diag: 42:42 note "candidate found by name lookup is 'VarAndFunction::I::key'"
//@ diag: 44:17 error "reference to 'key' is ambiguous"
//@ diag: 41:21 note "candidate found by name lookup is 'VarAndFunction::key'"
//@ diag: 42:42 note "candidate found by name lookup is 'VarAndFunction::I::key'"
//@ diag: 49:19 error "reference to 'key' is ambiguous"
//@ diag: 47:26 note "candidate found by name lookup is 'ClassAndFunction::key'"
//@ diag: 48:42 note "candidate found by name lookup is 'ClassAndFunction::I::key'"
//@ diag: 50:17 error "reference to 'key' is ambiguous"
//@ diag: 47:26 note "candidate found by name lookup is 'ClassAndFunction::key'"
//@ diag: 48:42 note "candidate found by name lookup is 'ClassAndFunction::I::key'"
//@ diag: 55:16 error "function template specialization 'f' ambiguously refers to more than one function template; explicitly specify additional template arguments to identify a particular function template"
//@ diag: 53:21 note "function template 'OverloadSet::f<int>' matches specialization [with T = int]"
//@ diag: 54:42 note "function template 'OverloadSet::I::f<int>' matches specialization [with T = int]"
//@ diag: 60:17 error "function template specialization 'f' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 58:21 note "function template 'DeducedOverloads::f<long>' matches specialization [with T = long]"
//@ diag: 59:42 note "function template 'DeducedOverloads::I::f<long>' matches specialization [with T = long]"

namespace Vars {
template<class T> T vt = 1;
inline namespace I { template<class T> T vt = 2; }
template<> int vt<int> = 3;
}
namespace Classes {
template<class T> struct C {};
inline namespace I { template<class T> struct C {}; }
template<> struct C<int> {};
}
namespace VarAndFunction {
template<class T> T key = 1;
inline namespace I { template<class T> T key(T x) { return x; } }
template<> int key<int> = 3;
template<> long key<long>(long x) { return x; }
}
namespace ClassAndFunction {
template<class T> struct key {};
inline namespace I { template<class T> T key(T x) { return x; } }
template<> struct key<int> {};
template<> long key<long>(long x) { return x; }
}
namespace OverloadSet {
template<class T> T f(T x) { return x; }
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f<int>(int x) { return x; }
}
namespace DeducedOverloads {
template<class T> T f(T x) { return x; }
inline namespace I { template<class T> T f(T x) { return x; } }
template<> long f(long x) { return x; }
}
