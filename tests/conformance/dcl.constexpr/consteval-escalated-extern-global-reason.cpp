// [expr.const]/17-20 (WP-4374 r2 H1): referencing an initializer-less global
// (`extern int`, `extern const int`) inside an escalated template body must
// not perturb `Oven::impure_count` or alter the immediate-escalation reason
// note recorded on `&a<int>` / `&b<int>`.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:19 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 16:34 note "declared here"
//@ diag: 16:48 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 19:19 error "cannot take address of immediate function 'b<int>' outside of an immediate invocation"
//@ diag: 17:34 note "declared here"
//@ diag: 17:48 note "'b<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
consteval int sq(int x) { return x * x; }
extern int eg;
extern const int ecg;
template <class T> constexpr int a(T) { return sq(eg); }
template <class T> constexpr int b(T) { return sq(ecg); }
int (*fa)(int) = &a<int>;
int (*fb)(int) = &b<int>;
