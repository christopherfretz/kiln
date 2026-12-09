// [expr.const]/18, [dcl.constexpr]: an immediate-escalating function odr-used
// before it is defined (as an NTTP, class-type NTTP member, constexpr or
// runtime variable initializer, runtime call, member template, or out-of-line
// defaulted constructor or comparison operator) is ill-formed when its later
// definition escalates to an immediate function (WP-4977).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 137:4 error "immediate function 'fwd9<int>' used before it is defined"
//@ diag: 139:4 note "in instantiation of function template specialization 'fwd9<int>' requested here"
//@ diag: 138:34 note "'fwd9<int>' defined here"
//@ diag: 138:51 note "'fwd9<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 139:3 error "non-type template argument is not a constant expression"
//@ diag: 139:3 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 138:34 note "declared here"
//@ diag: 144:32 error "immediate function 'PlainDef' used before it is defined"
//@ diag: 145:21 note "'PlainDef' defined here"
//@ diag: 145:21 note "'PlainDef' is an immediate constructor because the default initializer of 'm' contains a call to an immediate constructor 'M' and that call is not a constant expression"
//@ diag: 155:48 error "immediate function 'operator==' used before it is defined"
//@ diag: 156:25 note "'operator==' defined here"
//@ diag: 156:53 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 82:4 error "immediate function 'fwd1<int>' used before it is defined"
//@ diag: 82:4 note "in instantiation of function template specialization 'fwd1<int>' requested here"
//@ diag: 84:34 note "'fwd1<int>' defined here"
//@ diag: 84:51 note "'fwd1<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 88:3 error "immediate function 'fwd2<int>' used before it is defined"
//@ diag: 88:3 note "in instantiation of function template specialization 'fwd2<int>' requested here"
//@ diag: 89:34 note "'fwd2<int>' defined here"
//@ diag: 89:51 note "'fwd2<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 92:4 error "immediate function 'fwd3<int>' used before it is defined"
//@ diag: 92:4 note "in instantiation of function template specialization 'fwd3<int>' requested here"
//@ diag: 93:34 note "'fwd3<int>' defined here"
//@ diag: 93:51 note "'fwd3<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 97:11 error "immediate function 'fwd4<int>' used before it is defined"
//@ diag: 97:11 note "in instantiation of function template specialization 'fwd4<int>' requested here"
//@ diag: 98:34 note "'fwd4<int>' defined here"
//@ diag: 98:51 note "'fwd4<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 102:29 error "immediate function 'fwd5<int>' used before it is defined"
//@ diag: 102:29 note "in instantiation of function template specialization 'fwd5<int>' requested here"
//@ diag: 103:34 note "'fwd5<int>' defined here"
//@ diag: 103:51 note "'fwd5<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 106:19 error "immediate function 'fwd6<int>' used before it is defined"
//@ diag: 106:19 note "in instantiation of function template specialization 'fwd6<int>' requested here"
//@ diag: 107:34 note "'fwd6<int>' defined here"
//@ diag: 107:51 note "'fwd6<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 111:22 error "immediate function 'fwd7<int>' used before it is defined"
//@ diag: 111:22 note "in instantiation of function template specialization 'fwd7<int>' requested here"
//@ diag: 112:34 note "'fwd7<int>' defined here"
//@ diag: 112:51 note "'fwd7<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 118:8 error "immediate function 'fwd8<int>' used before it is defined"
//@ diag: 118:8 note "in instantiation of function template specialization 'ns::fwd8<int>' requested here"
//@ diag: 120:34 note "'fwd8<int>' defined here"
//@ diag: 120:51 note "'fwd8<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 126:7 error "immediate function 'm<int>' used before it is defined"
//@ diag: 126:7 note "in instantiation of function template specialization 'C::m<int>' requested here"
//@ diag: 127:37 note "'m<int>' defined here"
//@ diag: 127:51 note "'m<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 132:14 error "immediate function 'm<int>' used before it is defined"
//@ diag: 132:14 note "in instantiation of function template specialization 'CT<long>::m<int>' requested here"
//@ diag: 133:60 note "'m<int>' defined here"
//@ diag: 133:74 note "'m<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 148:37 error "immediate function 'TemplDef' used before it is defined"
//@ diag: 148:37 note "in instantiation of member function 'TemplDef<int>::TemplDef' requested here"
//@ diag: 149:43 note "'TemplDef' defined here"
//@ diag: 149:43 note "'TemplDef' is an immediate constructor because the default initializer of 'm' contains a call to an immediate constructor 'M' and that call is not a constant expression"
//@ diag: 159:58 error "immediate function 'operator==' used before it is defined"
//@ diag: 159:58 note "in instantiation of member function 'TemplEq<int>::operator==' requested here"
//@ diag: 160:47 note "'operator==' defined here"
//@ diag: 160:75 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"

consteval int sq(int x) { return x * x; }
int g;

template <int (*)(int)> struct Y {};
template <int (&)(int)> struct YR {};
struct Holder { int (*fp)(int); };
template <Holder> struct W {};

// 1. Pointer NTTP before escalating definition (also second use before def:
//    diagnosed once at the first use).
template <class T> constexpr int fwd1(T);
Y<&fwd1<int>> y1;
constexpr int (*p1_dup)(int) = &fwd1<int>;
template <class T> constexpr int fwd1(T) { return sq(g); }

// 2. Decayed pointer NTTP and reference NTTP before escalating definitions.
template <class T> constexpr int fwd2(T);
Y<fwd2<int>> y2;
template <class T> constexpr int fwd2(T) { return sq(g); }

template <class T> constexpr int fwd3(T);
YR<fwd3<int>> y3;
template <class T> constexpr int fwd3(T) { return sq(g); }

// 3. Class-type NTTP member before escalating definition.
template <class T> constexpr int fwd4(T);
W<Holder{&fwd4<int>}> w4;
template <class T> constexpr int fwd4(T) { return sq(g); }

// 4. constexpr and non-constexpr variable initializers before escalating defs.
template <class T> constexpr int fwd5(T);
constexpr int (*p5)(int) = &fwd5<int>;
template <class T> constexpr int fwd5(T) { return sq(g); }

template <class T> constexpr int fwd6(T);
int (*p6)(int) = &fwd6<int>;
template <class T> constexpr int fwd6(T) { return sq(g); }

// 5. Runtime call before escalating definition.
template <class T> constexpr int fwd7(T);
int call7() { return fwd7<int>(1); }
template <class T> constexpr int fwd7(T) { return sq(g); }

// 6. Namespaced function template and member function templates.
namespace ns {
template <class T> constexpr int fwd8(T);
}
Y<&ns::fwd8<int>> y8;
namespace ns {
template <class T> constexpr int fwd8(T) { return sq(g); }
}

struct C {
  template <class T> static constexpr int m(T);
};
Y<&C::m<int>> yc;
template <class T> constexpr int C::m(T) { return sq(g); }

template <class U> struct CT {
  template <class T> static constexpr int m(T);
};
Y<&CT<long>::m<int>> yct;
template <class U> template <class T> constexpr int CT<U>::m(T) { return sq(g); }

// 7. Use before escalating definition AND use after escalating definition.
template <class T> constexpr int fwd9(T);
Y<&fwd9<int>> y9_before;
template <class T> constexpr int fwd9(T) { return sq(g); }
Y<&fwd9<int>> y9_after;

// 8. Out-of-line defaulted constexpr constructors escalating.
struct M { int v = sq(g); };
struct PlainDef { M m; constexpr PlainDef(); };
PlainDef make_plain() { return PlainDef(); }
constexpr PlainDef::PlainDef() = default;

template <class T> struct TemplDef { M m; constexpr TemplDef(); };
TemplDef<int> make_templ() { return TemplDef<int>(); }
template <class T> constexpr TemplDef<T>::TemplDef() = default;

// 9. Out-of-line defaulted constexpr operator== escalating (plain class and
//    class template).
struct MEq { int v; consteval bool operator==(const MEq &) const { return true; } };
struct PlainEq { MEq m; constexpr bool operator==(const PlainEq &) const; };
bool eq_plain(PlainEq a, PlainEq b) { return a == b; }
constexpr bool PlainEq::operator==(const PlainEq &) const = default;

template <class T> struct TemplEq { MEq m; constexpr bool operator==(const TemplEq &) const; };
bool eq_templ(TemplEq<int> a, TemplEq<int> b) { return a == b; }
template <class T> constexpr bool TemplEq<T>::operator==(const TemplEq &) const = default;
