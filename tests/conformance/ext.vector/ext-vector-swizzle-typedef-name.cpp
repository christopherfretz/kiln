// Clang ext_vector_type swizzle result keeps the matching typedef name
// (`float2`) even when the typedef's underlying vector carries its written
// size expression (WP-3784).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:25 error "cannot initialize a variable of type 'int *' with an lvalue of type 'float2' (vector of 2 'float' values)"
typedef float float2 __attribute__((ext_vector_type(2)));
typedef float float4 __attribute__((ext_vector_type(4)));
void f(float4 v) { int *p = v.xy; }
