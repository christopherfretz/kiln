//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-unused-value -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
//@ strict-diags
//@ diag: 29:18 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 29:21 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 28:12 note "declared here"
//@ diag: 30:20 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 30:23 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 28:12 note "declared here"
//@ diag: 31:28 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 31:31 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 28:12 note "declared here"
//@ diag: 35:18 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 38:15 note "in instantiation of function template specialization 't<int>' requested here"
//@ diag: 35:21 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 34:28 note "declared here"
//@ diag: 36:20 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 36:23 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 34:28 note "declared here"
// WP-5656: a failed immediate invocation in the operand of an evaluated `typeid` is
// reported once, in a statement expression and out of it ([expr.const]/16).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
extern P gp;
P &g(int);
consteval int ce(int i) { return i; }
void f(int n) {
  (void)typeid(g(ce(n)));
  (void)typeid(*({ ce(n); &gp; }));
  (void)typeid(*({ int k = ce(n); &g(k); }));
  (void)typeid(*({ ce(1); &gp; }));
}
template<class T> void t(T n) {
  (void)typeid(g(ce(n)));
  (void)typeid(*({ ce(n); &gp; }));
}
template void t(int);
