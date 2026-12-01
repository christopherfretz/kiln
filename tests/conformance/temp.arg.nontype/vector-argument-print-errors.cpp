// [temp.arg.nontype]: diagnostic printing of vector-typed non-type template
// arguments matches clang (`{1, 2, 3, 4}`, `{0, 0, 0, 0}`, float hex/scientific,
// `bool` ext vectors, `short` / `signed char` / `unsigned long` vectors without
// type casts or char quotes) (WP-3896).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(int)))) int' (vector of 4 'int' values)"
//@ diag: 30:26 note "in instantiation of default member initializer 'S<{1, 2, 3, 4}>::x' requested here"
//@ diag: 32:19 note "in evaluation of exception specification for 'S<{1, 2, 3, 4}>::S' needed here"
//@ diag: 30:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(int)))) int' (vector of 4 'int' values)"
//@ diag: 30:26 note "in instantiation of default member initializer 'S<{0, 0, 0, 0}>::x' requested here"
//@ diag: 33:19 note "in evaluation of exception specification for 'S<{0, 0, 0, 0}>::S' needed here"
//@ diag: 30:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values)"
//@ diag: 30:26 note "in instantiation of default member initializer 'S<{1.000000e+00, -0.000000e+00, 0.000000e+00, 2.500000e+00}>::x' requested here"
//@ diag: 34:33 note "in evaluation of exception specification for 'S<{1.000000e+00, -0.000000e+00, 0.000000e+00, 2.500000e+00}>::S' needed here"
//@ diag: 30:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type 'bool __attribute__((ext_vector_type(4)))' (vector of 4 'bool' values)"
//@ diag: 30:26 note "in instantiation of default member initializer 'S<{true, false, true, false}>::x' requested here"
//@ diag: 35:34 note "in evaluation of exception specification for 'S<{true, false, true, false}>::S' needed here"
//@ diag: 30:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(signed char)))) signed char' (vector of 4 'signed char' values)"
//@ diag: 30:26 note "in instantiation of default member initializer 'S<{65, 66, 0, -1}>::x' requested here"
//@ diag: 36:23 note "in evaluation of exception specification for 'S<{65, 66, 0, -1}>::S' needed here"
//@ diag: 31:34 error "cannot initialize a variable of type 'int' with an rvalue of type '__attribute__((__vector_size__(2 * sizeof(unsigned long)))) unsigned long' (vector of 2 'unsigned long' values)"
//@ diag: 37:12 note "in instantiation of function template specialization 'f<{1, 2}>' requested here"
typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
typedef signed char v4c __attribute__((vector_size(4)));
typedef unsigned long v2ul __attribute__((vector_size(16)));
template <auto V> struct S { int x = V; };
template <auto V> void f() { int z = V; }
S<v4{1, 2, 3, 4}> s1;
S<v4{0, 0, 0, 0}> s2;
S<v4f{1.0f, -0.0f, 0.0f, 2.5f}> s3;
S<bv4{true, false, true, false}> s4;
S<v4c{65, 66, 0, -1}> s5;
void g() { f<v2ul{1, 2}>(); }
