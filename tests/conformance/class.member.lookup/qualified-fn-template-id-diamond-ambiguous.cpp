// [class.member.lookup]/6, [temp.names]/1: an ambiguous qualified or
// unqualified member template-id through a non-virtual diamond (non-static
// member or mixed static/non-static overload set) or distinct base classes
// (including different arities, operator templates, member type/variable
// templates, and dependent `template` instantiations) is ill-formed.
//@ verify
//@ args: -std=c++20 -ferror-limit=0

// 1. Non-static member function template in a non-virtual diamond.
struct A {
  template<class T> int ns(T) { return 1; } // expected-note 7 {{member found by ambiguous name lookup}}
};
struct B1 : A {};
struct B2 : A {};
struct D : B1, B2 {
  int f() { return D::ns<int>(1); } // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
  int g() { return ns<int>(1); } // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
};
int (A::*pm1)(int) = &D::ns<int>; // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
int (A::*pm2)(int) = &D::template ns<int>; // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
int call_out() { return D::ns<int>(1); } // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
using U1 = decltype(&D::ns<int>); // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
template<class U> auto dep_addr() { return &U::template ns<int>; } // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
auto pm3 = dep_addr<D>(); // expected-note {{in instantiation of function template specialization 'dep_addr<D>' requested here}}

// 2. Mixed static + non-static overload sets in a non-virtual diamond.
struct M2 {
  template<class T> static int mix2(T) { return 1; } // expected-note {{member found by ambiguous name lookup}}
  int mix2(int) { return 2; }
};
struct M2B1 : M2 {};
struct M2B2 : M2 {};
struct M2D : M2B1, M2B2 {};
int use_m2() { return M2D::mix2<int>(1); } // expected-error {{non-static member 'mix2' found in multiple base-class subobjects of type 'M2':}}

struct M2Rev {
  int mix2r(int) { return 2; } // expected-note {{member found by ambiguous name lookup}}
  template<class T> static int mix2r(T) { return 1; }
};
struct M2RB1 : M2Rev {};
struct M2RB2 : M2Rev {};
struct M2RD : M2RB1, M2RB2 {};
int use_m2r() { return M2RD::mix2r<int>(1); } // expected-error {{non-static member 'mix2r' found in multiple base-class subobjects of type 'M2Rev':}}

struct M3 {
  static int mix3(int) { return 2; }
  template<class T> int mix3(T) { return 1; } // expected-note {{member found by ambiguous name lookup}}
};
struct M3B1 : M3 {};
struct M3B2 : M3 {};
struct M3D : M3B1, M3B2 {};
int use_m3() { return M3D::mix3<int>(1); } // expected-error {{non-static member 'mix3' found in multiple base-class subobjects of type 'M3':}}

// 3. Distinct base classes declaring static/non-static function templates
//    (different arities so overload resolution alone would not reject).
struct A1 {
  template<class T> static int k(T) { return 1; } // expected-note 3 {{member found by ambiguous name lookup}}
};
struct A2 {
  template<class T> static int k(T, int) { return 2; } // expected-note 3 {{member found by ambiguous name lookup}}
};
struct D2 : A1, A2 {};
int use_d2() { return D2::k<int>(1); } // expected-error {{member 'k' found in multiple base classes of different types}}
constexpr auto sz_d2 = sizeof(D2::k<int>(1)); // expected-error {{member 'k' found in multiple base classes of different types}}
template<class U> int dep_k() { return U::template k<int>(1); } // expected-error {{member 'k' found in multiple base classes of different types}}
int use_dep_k = dep_k<D2>(); // expected-note {{in instantiation of function template specialization 'dep_k<D2>' requested here}}

struct N1 {
  template<class T> int nk(T) { return 1; } // expected-note {{member found by ambiguous name lookup}}
};
struct N2 {
  template<class T> int nk(T, int) { return 2; } // expected-note {{member found by ambiguous name lookup}}
};
struct ND : N1, N2 {};
int (N1::*npm)(int) = &ND::nk<int>; // expected-error {{member 'nk' found in multiple base classes of different types}}

struct O1 {
  static int ov(int) { return 1; } // expected-note {{member found by ambiguous name lookup}}
  template<class T> static int ov(T) { return 2; }
};
struct O2 {
  template<class T> static int ov(T, int) { return 3; } // expected-note {{member found by ambiguous name lookup}}
};
struct OD : O1, O2 {};
int use_od() { return OD::ov<int>(1); } // expected-error {{member 'ov' found in multiple base classes of different types}}

// 4. Operator function template-ids in diamond and distinct bases.
struct OpA {
  template<class T> int operator()(T) { return 1; } // expected-note 2 {{member found by ambiguous name lookup}}
};
struct OpB1 : OpA {};
struct OpB2 : OpA {};
struct OpD : OpB1, OpB2 {};
int (OpA::*opm1)(int) = &OpD::operator()<int>; // expected-error {{non-static member 'operator()' found in multiple base-class subobjects of type 'OpA':}}

struct Op1 {
  template<class T> int operator()(T) { return 1; } // expected-note 2 {{member found by ambiguous name lookup}}
};
struct Op2 {
  template<class T> int operator()(T, int) { return 2; } // expected-note 2 {{member found by ambiguous name lookup}}
};
struct OpD2 : Op1, Op2 {};
int (Op1::*opm2)(int) = &OpD2::operator()<int>; // expected-error {{member 'operator()' found in multiple base classes of different types}}

template<class U> auto dep_op() { return &U::template operator()<int>; } // expected-error {{non-static member 'operator()' found in multiple base-class subobjects of type 'OpA':}} expected-error {{member 'operator()' found in multiple base classes of different types}}
auto opm3 = dep_op<OpD>(); // expected-note {{in instantiation of function template specialization 'dep_op<OpD>' requested here}}
auto opm4 = dep_op<OpD2>(); // expected-note {{in instantiation of function template specialization 'dep_op<OpD2>' requested here}}

// 5. Member class, alias, and variable templates in distinct bases.
struct T1 {
  template<class T> struct S { S(int) {} static constexpr int v = 1; }; // expected-note 3 {{member found by ambiguous name lookup}}
  template<class T> using Al = T; // expected-note {{member found by ambiguous name lookup}}
  template<class T> static constexpr int vt = 1; // expected-note {{member found by ambiguous name lookup}}
};
struct T2 {
  template<class T> struct S { S(int) {} static constexpr int v = 2; }; // expected-note 3 {{member found by ambiguous name lookup}}
  template<class T> using Al = T*; // expected-note {{member found by ambiguous name lookup}}
  template<class T> static constexpr int vt = 2; // expected-note {{member found by ambiguous name lookup}}
};
struct TD2 : T1, T2 {};
TD2::S<int> ts1(1); // expected-error {{member 'S' found in multiple base classes of different types}}
auto ts2 = TD2::S<int>(1); // expected-error {{member 'S' found in multiple base classes of different types}}
int ts3 = TD2::S<int>::v; // expected-error {{member 'S' found in multiple base classes of different types}}
TD2::Al<int> tal; // expected-error {{member 'Al' found in multiple base classes of different types}}
template<class U> int dep_vt() { return U::template vt<int>; } // expected-error {{member 'vt' found in multiple base classes of different types}}
int tvt = dep_vt<TD2>(); // expected-note {{in instantiation of function template specialization 'dep_vt<TD2>' requested here}}
template<class U> typename U::template S<int> dep_ty(); // expected-note {{candidate template ignored: substitution failure [with U = TD2]: member 'S' found in multiple base classes of different types}}
auto tty = dep_ty<TD2>(); // expected-error {{no matching function for call to 'dep_ty'}}

// 6. Dependent diamond inside a class template.
template<class T> struct TA {
  template<class U> int tns(U) { return 1; } // expected-note {{member found by ambiguous name lookup}}
};
template<class T> struct TB1 : TA<T> {};
template<class T> struct TB2 : TA<T> {};
template<class T> struct TDep : TB1<T>, TB2<T> {
  int f() { return TDep::template tns<int>(1); } // expected-error {{non-static member 'tns' found in multiple base-class subobjects of type 'TA<int>':}}
};
int use_tdep() { TDep<int> t; return t.f(); } // expected-note {{in instantiation of member function 'TDep<int>::f' requested here}}
