// [over.over]/1, /3, [temp.inst]/5, [basic.def.odr]/3, /7, [expr.const]/18-20:
// provisional odr-use of an early-resolved template-id commits `mark_function_referenced`
// before checking for an immediate function, so specializations that escalate to
// immediate during instantiation are diagnosed when selected (top level, in a
// template, as a member pointer, or cast to void), while retargeted uses are
// accepted without instantiating or escalating the unselected overload.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 33:19 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 27:33 note "declared here"
//@ diag: 27:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 43:13 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 27:33 note "declared here"
//@ diag: 27:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 44:14 error "cannot take address of immediate function 'm<int>' outside of an immediate invocation"
//@ diag: 30:35 note "declared here"
//@ diag: 30:55 note "m<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 45:10 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 27:33 note "declared here"
//@ diag: 27:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 39:10 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 49:24 note "in instantiation of function template specialization 'use<int (*)(int)>' requested here"
//@ diag: 27:33 note "declared here"
//@ diag: 27:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }
template<class T, class U> constexpr int a(T, U) { return 2; }
struct S {
  template<class T> constexpr int m(T) const { return sq(g); }
};

int (*fa)(int) = &a<int>;
int (*fb)(int, long) = &a<int>;
consteval int ap(int (*p)(int, long)) { return p(1, 2); }
int z = ap(&a<int>);

template<class P> P use() {
  P p = &a<int>;
  return p;
}
void h() {
  auto p1 = a<int>;
  auto p2 = &S::m<int>;
  (void)&a<int>;
  (void)p1; (void)p2;
}
auto ok_retarget = use<int (*)(int, long)>();
auto bad_nonretarget = use<int (*)(int)>();
