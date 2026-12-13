// [expr.const]/18-20 (WP-4977): clang's `DiagnoseImmediateEscalatingReason`
// finds any overloaded operator call (`CXXOperatorCallExpr`: binary, unary,
// subscript `[]`, call `()`) through its `DeclRefExpr` callee and reports
// "evaluates the address of" (at the operator token, except `[]`/`()` at the
// object expression's begin), matching clang 19 and 22.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 42:32 error "call to immediate function 'f_bin<S>' is not a constant expression"
//@ diag: 37:62 note "'f_bin<S>' is an immediate function because its body evaluates the address of a consteval function 'operator+'"
//@ diag: 42:38 note "function parameter 'a' with unknown value cannot be used in a constant expression"
//@ diag: 42:38 note "in call to 'S(a)'"
//@ diag: 42:15 note "declared here"
//@ diag: 43:26 error "call to immediate function 'f_un<S>' is not a constant expression"
//@ diag: 38:53 note "'f_un<S>' is an immediate function because its body evaluates the address of a consteval function 'operator-'"
//@ diag: 43:31 note "function parameter 'a' with unknown value cannot be used in a constant expression"
//@ diag: 43:31 note "in call to 'S(a)'"
//@ diag: 43:14 note "declared here"
//@ diag: 44:27 error "call to immediate function 'f_sub<S>' is not a constant expression"
//@ diag: 39:54 note "'f_sub<S>' is an immediate function because its body evaluates the address of a consteval function 'operator[]'"
//@ diag: 44:33 note "function parameter 'a' with unknown value cannot be used in a constant expression"
//@ diag: 44:33 note "in call to 'S(a)'"
//@ diag: 44:15 note "declared here"
//@ diag: 45:28 error "call to immediate function 'f_call<S>' is not a constant expression"
//@ diag: 40:55 note "'f_call<S>' is an immediate function because its body evaluates the address of a consteval function 'operator()'"
//@ diag: 45:35 note "function parameter 'a' with unknown value cannot be used in a constant expression"
//@ diag: 45:35 note "in call to 'S(a)'"
//@ diag: 45:16 note "declared here"
struct S {
  int v;
  consteval int operator+(const S &o) const { return v + o.v; }
  consteval int operator-() const { return -v; }
  consteval int operator[](int i) const { return v + i; }
  consteval int operator()(int i) const { return v + i; }
};

template <class T> constexpr int f_bin(T a, T b) { return a  +  b; }
template <class T> constexpr int f_un(T a) { return -  a; }
template <class T> constexpr int f_sub(T a) { return a  [1]; }
template <class T> constexpr int f_call(T a) { return a  (1); }

int use_bin(S a, S b) { return f_bin(a, b); }
int use_un(S a) { return f_un(a); }
int use_sub(S a) { return f_sub(a); }
int use_call(S a) { return f_call(a); }
