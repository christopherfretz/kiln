// [expr.const]/18, [basic.def.odr]/8: default arguments and default member
// initializers odr-use an immediate-escalating function only when used before
// its escalating definition; unused ones produce no error (WP-4977).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 21:37 error "immediate function 'f_darg_used<int>' used before it is defined"
//@ diag: 21:37 note "in instantiation of function template specialization 'f_darg_used<int>' requested here"
//@ diag: 23:34 note "'f_darg_used<int>' defined here"
//@ diag: 23:58 note "'f_darg_used<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 33:20 error "immediate function 'f_nsdmi_used<int>' used before it is defined"
//@ diag: 33:20 note "in instantiation of function template specialization 'f_nsdmi_used<int>' requested here"
//@ diag: 36:34 note "'f_nsdmi_used<int>' defined here"
//@ diag: 36:59 note "'f_nsdmi_used<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"

consteval int sq(int x) { return x * x; }
int g;

// 1. Used default argument before escalating definition -> error.
template <class T> constexpr int f_darg_used(T);
void call_darg_used(int (*)(int) = &f_darg_used<int>);
void use_darg() { call_darg_used(); }
template <class T> constexpr int f_darg_used(T) { return sq(g); }

// 2. Unused default argument before escalating definition -> no error.
template <class T> constexpr int f_darg_unused(T);
void call_darg_unused(int (*)(int) = &f_darg_unused<int>);
template <class T> constexpr int f_darg_unused(T) { return sq(g); }

// 3. Default member initializer used by a variable before escalating def -> error.
template <class T> constexpr int f_nsdmi_used(T);
struct UsedNsdmi {
  int (*p)(int) = &f_nsdmi_used<int>;
};
UsedNsdmi un;
template <class T> constexpr int f_nsdmi_used(T) { return sq(g); }

// 4. Default member initializer in a class never constructed -> no error.
template <class T> constexpr int f_nsdmi_unused(T);
struct UnusedNsdmi {
  int (*p)(int) = &f_nsdmi_unused<int>;
};
template <class T> constexpr int f_nsdmi_unused(T) { return sq(g); }
