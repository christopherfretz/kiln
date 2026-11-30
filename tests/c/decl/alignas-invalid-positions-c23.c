// C23 6.7.5: alignas / _Alignas in invalid positions (function, parameter,
// bit-field including unnamed, typedef, register variable).
//@ std: c23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 17:1 error "'_Alignas' attribute only applies to variables and fields"
//@ diag: 18:8 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 20:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 21:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 22:3 error "'_Alignas' attribute cannot be applied to a bit-field"
//@ diag: 24:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 25:9 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 26:16 error "'alignas' attribute cannot be applied to a variable with 'register' storage class"
//@ diag: 27:13 error "'alignas' attribute cannot be applied to a bit-field"
alignas(8) void fn1(void);
_Alignas(8) void fn2(void);
void p(alignas(8) int x);
struct S {
  alignas(8) int bf : 4;
  alignas(8) int : 4;
  _Alignas(8) int : 0;
};
alignas(8) typedef int T1;
typedef alignas(8) int T2;
void r(void) { alignas(8) register int x = 0; (void)x; }
struct S2 { alignas(8) int b : 3; };
