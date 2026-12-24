// [dcl.init.list]/7: a constant that does not fit is reported with its
// value in an unevaluated operand too, and what is not a constant is not
// (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:15 error "constant expression evaluates to 600 which cannot be narrowed to type 'char'"
//@ diag: 21:15 note "insert an explicit cast to silence this issue"
//@ diag: 22:21 error "constant expression evaluates to 601 which cannot be narrowed to type 'char'"
//@ diag: 22:21 note "insert an explicit cast to silence this issue"
//@ diag: 23:15 error "non-constant-expression cannot be narrowed from type 'int' to 'char' in initializer list"
//@ diag: 23:15 note "insert an explicit cast to silence this issue"
//@ diag: 24:15 error "non-constant-expression cannot be narrowed from type 'int' to 'char' in initializer list"
//@ diag: 24:15 note "insert an explicit cast to silence this issue"
template <int N> constexpr int fn() { return N; }
template <int N> constexpr int var = N;
template <int N> int plain() { return N; }
int obj = 1;
template <int N> struct Conv { constexpr operator int() const { return N; } };

decltype(char{fn<600>()}) *p1;
int n = sizeof(char{var<601>});
decltype(char{plain<1>()}) *p3;
decltype(char{obj}) *p4;
