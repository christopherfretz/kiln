// WP-4615: lookup precedes function template deduction.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang accepts these mixed-kind unqualified specializations.
//@ diag: 27:16 error "reference to 'f' is ambiguous"
//@ diag: 25:21 note "candidate found by name lookup is 'VarOutside::f'"
//@ diag: 26:42 note "candidate found by name lookup is 'VarOutside::I::f'"
//@ diag: 32:16 error "reference to 'f' is ambiguous"
//@ diag: 30:21 note "candidate found by name lookup is 'VarInside::f'"
//@ diag: 31:42 note "candidate found by name lookup is 'VarInside::I::f'"
//@ diag: 37:16 error "reference to 'f' is ambiguous"
//@ diag: 35:26 note "candidate found by name lookup is 'ClassOutside::f'"
//@ diag: 36:42 note "candidate found by name lookup is 'ClassOutside::I::f'"
//@ diag: 42:16 error "reference to 'f' is ambiguous"
//@ diag: 40:21 note "candidate found by name lookup is 'ClassInside::f'"
//@ diag: 41:47 note "candidate found by name lookup is 'ClassInside::I::f'"
//@ diag: 47:16 error "reference to 'f' is ambiguous"
//@ diag: 45:5 note "candidate found by name lookup is 'PlainVariable::f'"
//@ diag: 46:42 note "candidate found by name lookup is 'PlainVariable::I::f'"

// The class and variable templates can occur on either side of the inline set.

namespace VarOutside {
template<class T> T f = 1;
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
}
namespace VarInside {
template<class T> T f(T x) { return x; }
inline namespace I { template<class T> T f = 1; }
template<> int f(int x) { return x; }
}
namespace ClassOutside {
template<class T> struct f {};
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
}
namespace ClassInside {
template<class T> T f(T x) { return x; }
inline namespace I { template<class T> struct f {}; }
template<> int f(int x) { return x; }
}
namespace PlainVariable {
int f;
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f<int>(int x) { return x; }
}
