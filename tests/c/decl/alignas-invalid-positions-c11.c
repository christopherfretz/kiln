// C11 6.7.5/2: _Alignas shall not be specified in the declaration of a typedef,
// a bit-field (named or unnamed), a function, a parameter, or an object
// declared with the register storage-class specifier.
//@ std: c11
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:1 error "'_Alignas' attribute only applies to variables and fields"
//@ diag: 16:8 error "'_Alignas' attribute cannot be applied to a function parameter"
//@ diag: 18:3 error "'_Alignas' attribute cannot be applied to a bit-field"
//@ diag: 19:3 error "'_Alignas' attribute cannot be applied to a bit-field"
//@ diag: 20:3 error "'_Alignas' attribute cannot be applied to a bit-field"
//@ diag: 22:1 error "'_Alignas' attribute only applies to variables and fields"
//@ diag: 23:9 error "'_Alignas' attribute only applies to variables and fields"
//@ diag: 24:16 error "'_Alignas' attribute cannot be applied to a variable with 'register' storage class"
_Alignas(8) void fn(void);
void p(_Alignas(8) int x);
struct S {
  _Alignas(8) int bf : 4;
  _Alignas(8) int : 4;
  _Alignas(8) int : 0;
};
_Alignas(8) typedef int T1;
typedef _Alignas(8) int T2;
void r(void) { _Alignas(8) register int x = 0; (void)x; }
