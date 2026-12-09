// [over.over]/1, /3, [dcl.init.aggr], [basic.def.odr]/3, /7,
// [expr.const]/18-20: verify-only parenthesized aggregate initialization
// trials must preserve the caller's provisional template-id use so the
// real initialization instantiates and escalates a constexpr template to
// an immediate function and diagnoses taking its address.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:11 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 24:33 note "declared here"
//@ diag: 24:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 28:24 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 24:33 note "declared here"
//@ diag: 24:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 29:12 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 24:33 note "declared here"
//@ diag: 24:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 31:39 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 32:8 note "in instantiation of function template specialization 'use<S>' requested here"
//@ diag: 24:33 note "declared here"
//@ diag: 24:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
consteval int sq(int x) { return x * x; }
int gv;
template<class T> constexpr int a(T) { return sq(gv); }
struct S { int (*p)(int); };

S s1 = S(&a<int>);
S s2 = static_cast<S>(&a<int>);
S s3 = (S)&a<int>;

template<class X> X use() { return X(&a<int>); }
S s4 = use<S>();
