// WP-4615: lookup precedes function template deduction.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang accepts these mixed-kind unqualified specializations.
//@ diag: 51:16 error "reference to 'f' is ambiguous"
//@ diag: 49:21 note "candidate found by name lookup is 'VarOutside::f'"
//@ diag: 50:42 note "candidate found by name lookup is 'VarOutside::I::f'"
//@ diag: 56:16 error "reference to 'f' is ambiguous"
//@ diag: 54:21 note "candidate found by name lookup is 'VarInside::f'"
//@ diag: 55:42 note "candidate found by name lookup is 'VarInside::I::f'"
//@ diag: 61:16 error "reference to 'f' is ambiguous"
//@ diag: 59:26 note "candidate found by name lookup is 'ClassOutside::f'"
//@ diag: 60:42 note "candidate found by name lookup is 'ClassOutside::I::f'"
//@ diag: 66:16 error "reference to 'f' is ambiguous"
//@ diag: 64:21 note "candidate found by name lookup is 'ClassInside::f'"
//@ diag: 65:47 note "candidate found by name lookup is 'ClassInside::I::f'"
//@ diag: 71:16 error "reference to 'f' is ambiguous"
//@ diag: 69:5 note "candidate found by name lookup is 'PlainVariable::f'"
//@ diag: 70:42 note "candidate found by name lookup is 'PlainVariable::I::f'"
//@ diag: 76:16 error "reference to 'f' is ambiguous"
//@ diag: 74:8 note "candidate found by name lookup is 'PlainStruct::f'"
//@ diag: 75:42 note "candidate found by name lookup is 'PlainStruct::I::f'"
//@ diag: 77:16 error "reference to 'f' is ambiguous"
//@ diag: 74:8 note "candidate found by name lookup is 'PlainStruct::f'"
//@ diag: 75:42 note "candidate found by name lookup is 'PlainStruct::I::f'"
//@ diag: 82:16 error "reference to 'f' is ambiguous"
//@ diag: 80:12 note "candidate found by name lookup is 'PlainEnum::f'"
//@ diag: 81:42 note "candidate found by name lookup is 'PlainEnum::I::f'"
//@ diag: 83:16 error "reference to 'f' is ambiguous"
//@ diag: 80:12 note "candidate found by name lookup is 'PlainEnum::f'"
//@ diag: 81:42 note "candidate found by name lookup is 'PlainEnum::I::f'"
//@ diag: 88:16 error "reference to 'f' is ambiguous"
//@ diag: 86:11 note "candidate found by name lookup is 'PlainNamespace::f'"
//@ diag: 87:42 note "candidate found by name lookup is 'PlainNamespace::I::f'"
//@ diag: 89:16 error "reference to 'f' is ambiguous"
//@ diag: 86:11 note "candidate found by name lookup is 'PlainNamespace::f'"
//@ diag: 87:42 note "candidate found by name lookup is 'PlainNamespace::I::f'"
//@ diag: 94:16 error "reference to 'f' is ambiguous"
//@ diag: 92:13 note "candidate found by name lookup is 'PlainTypedef::f'"
//@ diag: 93:42 note "candidate found by name lookup is 'PlainTypedef::I::f'"
//@ diag: 95:16 error "reference to 'f' is ambiguous"
//@ diag: 92:13 note "candidate found by name lookup is 'PlainTypedef::f'"
//@ diag: 93:42 note "candidate found by name lookup is 'PlainTypedef::I::f'"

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
namespace PlainStruct {
struct f {};
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
template<> int f<int>(int x) { return x; }
}
namespace PlainEnum {
enum class f { zero };
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
template<> int f<int>(int x) { return x; }
}
namespace PlainNamespace {
namespace f {}
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
template<> int f<int>(int x) { return x; }
}
namespace PlainTypedef {
typedef int f;
inline namespace I { template<class T> T f(T x) { return x; } }
template<> int f(int x) { return x; }
template<> int f<int>(int x) { return x; }
}
