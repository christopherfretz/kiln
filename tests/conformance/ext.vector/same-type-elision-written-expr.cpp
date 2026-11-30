// Written vector_size expressions create distinct sugared type nodes in the
// AST, so diagnostic same-type elision must ignore written-expression sugar
// while still distinguishing distinct typedef aliases or element-type sugar.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 17:12 error "invalid operands to binary expression ('__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values) and '__attribute__((__vector_size__(4 * sizeof(float)))) float')"
//@ diag: 24:12 error "invalid operands to binary expression ('__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values) and '__attribute__((__vector_size__(4 * sizeof(float)))) float')"
//@ diag: 31:12 error "invalid operands to binary expression ('__attribute__((__vector_size__(4 * sizeof(F)))) F' (vector of 4 'F' values) and '__attribute__((__vector_size__(4 * sizeof(F)))) F')"
//@ diag: 37:12 error "invalid operands to binary expression ('__attribute__((__vector_size__(4 * sizeof(F)))) F' (vector of 4 'F' values) and '__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values))"
//@ diag: 45:12 error "invalid operands to binary expression ('v4f1' (vector of 4 'float' values) and 'v4f2' (vector of 4 'float' values))"
//@ diag: 51:12 error "invalid operands to binary expression ('v4f1' (vector of 4 'float' values) and '__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values))"

void same_written_literal() {
  float __attribute__((vector_size(16))) a;
  float __attribute__((vector_size(16))) b;
  (void)(a % b);
}

constexpr int N = 16;
void different_written_expr() {
  float __attribute__((vector_size(16))) a;
  float __attribute__((vector_size(N))) b;
  (void)(a % b);
}

using F = float;
void same_alias_elem() {
  F __attribute__((vector_size(16))) a;
  F __attribute__((vector_size(N))) b;
  (void)(a % b);
}

void different_elem_sugar() {
  F __attribute__((vector_size(16))) a;
  float __attribute__((vector_size(16))) b;
  (void)(a % b);
}

typedef float v4f1 __attribute__((vector_size(16)));
typedef float v4f2 __attribute__((vector_size(16)));
void different_typedefs() {
  v4f1 a;
  v4f2 b;
  (void)(a % b);
}

void typedef_vs_inline() {
  v4f1 a;
  float __attribute__((vector_size(16))) b;
  (void)(a % b);
}
