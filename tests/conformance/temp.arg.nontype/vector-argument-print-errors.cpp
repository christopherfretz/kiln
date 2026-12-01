// [temp.arg.nontype]: diagnostic printing of vector-typed non-type template
// arguments matches clang (`{1, 2, 3, 4}`, `{0, 0, 0, 0}`, float hex/scientific,
// `bool` ext vectors, `short` / `signed char` / `unsigned long` vectors without
// type casts or char quotes, arrays of vectors inside class NTTPs, and pointer
// NTTPs into vector arrays) (WP-3896).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 55:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(int)))) int' (vector of 4 'int' values)"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<{1, 2, 3, 4}>::x' requested here"
//@ diag: 58:19 note "in evaluation of exception specification for 'S<{1, 2, 3, 4}>::S' needed here"
//@ diag: 55:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(int)))) int' (vector of 4 'int' values)"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<{0, 0, 0, 0}>::x' requested here"
//@ diag: 59:19 note "in evaluation of exception specification for 'S<{0, 0, 0, 0}>::S' needed here"
//@ diag: 55:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(float)))) float' (vector of 4 'float' values)"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<{1.000000e+00, -0.000000e+00, 0.000000e+00, 2.500000e+00}>::x' requested here"
//@ diag: 60:33 note "in evaluation of exception specification for 'S<{1.000000e+00, -0.000000e+00, 0.000000e+00, 2.500000e+00}>::S' needed here"
//@ diag: 55:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type 'bool __attribute__((ext_vector_type(4)))' (vector of 4 'bool' values)"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<{true, false, true, false}>::x' requested here"
//@ diag: 61:34 note "in evaluation of exception specification for 'S<{true, false, true, false}>::S' needed here"
//@ diag: 55:38 error "cannot initialize a member subobject of type 'int' with an rvalue of type '__attribute__((__vector_size__(4 * sizeof(signed char)))) signed char' (vector of 4 'signed char' values)"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<{65, 66, 0, -1}>::x' requested here"
//@ diag: 62:23 note "in evaluation of exception specification for 'S<{65, 66, 0, -1}>::S' needed here"
//@ diag: 55:38 error "no viable conversion from 'const A2' to 'int'"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>::x' requested here"
//@ diag: 63:37 note "in evaluation of exception specification for 'S<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>::S' needed here"
//@ diag: 55:38 error "no viable conversion from 'const A1' to 'int'"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<A1{{{1, 2, 3}, {4, 5, 6}}}>::x' requested here"
//@ diag: 64:31 note "in evaluation of exception specification for 'S<A1{{{1, 2, 3}, {4, 5, 6}}}>::S' needed here"
//@ diag: 55:38 error "no viable conversion from 'const B2' to 'int'"
//@ diag: 55:26 note "in instantiation of default member initializer 'S<B2{{{true, false, true, false}, {false, true, false, true}}}>::x' requested here"
//@ diag: 65:65 note "in evaluation of exception specification for 'S<B2{{{true, false, true, false}, {false, true, false, true}}}>::S' needed here"
//@ diag: 56:34 error "cannot initialize a variable of type 'int' with an rvalue of type '__attribute__((__vector_size__(2 * sizeof(unsigned long)))) unsigned long' (vector of 2 'unsigned long' values)"
//@ diag: 67:3 note "in instantiation of function template specialization 'f<{1, 2}>' requested here"
//@ diag: 57:50 error "no viable conversion from 'Tag' to 'int'"
//@ diag: 68:3 note "in instantiation of function template specialization 'fp<&arr[1]>' requested here"
//@ diag: 57:50 error "no viable conversion from 'Tag' to 'int'"
//@ diag: 69:3 note "in instantiation of function template specialization 'fp<&arr[2]>' requested here"
//@ diag: 57:50 error "no viable conversion from 'Tag' to 'int'"
//@ diag: 70:3 note "in instantiation of function template specialization 'fp<&arr3[1]>' requested here"
//@ diag: 57:50 error "no viable conversion from 'Tag' to 'int'"
//@ diag: 71:3 note "in instantiation of function template specialization 'fp<&barr[1]>' requested here"
typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef int i3 __attribute__((ext_vector_type(3)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
typedef signed char v4c __attribute__((vector_size(4)));
typedef unsigned long v2ul __attribute__((vector_size(16)));
struct A2 { v4 a[2]; };
struct A1 { i3 a[2]; };
struct B2 { bv4 a[2]; };
v4 arr[2];
i3 arr3[2];
bv4 barr[2];
template <auto V> struct S { int x = V; };
template <auto V> void f() { int z = V; }
template <auto P> void fp() { struct Tag {}; int z = ((void)P, Tag{}); }
S<v4{1, 2, 3, 4}> s1;
S<v4{0, 0, 0, 0}> s2;
S<v4f{1.0f, -0.0f, 0.0f, 2.5f}> s3;
S<bv4{true, false, true, false}> s4;
S<v4c{65, 66, 0, -1}> s5;
S<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}> s6;
S<A1{{{1, 2, 3}, {4, 5, 6}}}> s7;
S<B2{{{true, false, true, false}, {false, true, false, true}}}> s8;
void g() {
  f<v2ul{1, 2}>();
  fp<&arr[1]>();
  fp<&arr[2]>();
  fp<&arr3[1]>();
  fp<&barr[1]>();
}
