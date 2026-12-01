// Vector non-type template arguments, arrays of vectors inside class NTTPs
// (including non-power-of-two `ext_vector_type` and bit-packed `bool` ext
// vectors), and pointer/reference NTTPs into vector arrays (WP-3896).
typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef short v4s __attribute__((vector_size(8)));
typedef int i3 __attribute__((ext_vector_type(3)));
typedef int i5 __attribute__((ext_vector_type(5)));
typedef int ev4 __attribute__((ext_vector_type(4)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
typedef bool bv24 __attribute__((ext_vector_type(24)));
struct Box { v4 v; };
struct A2 { v4 a[2]; };
struct A1 { i3 a[2]; };
struct A5 { i5 a[2]; };
struct B2 { bv4 a[2]; };
struct B24 { bv24 a[2]; };
struct M2 { v4 a[2][2]; };
v4 arr[2];
v4 v_g;
const v4 cv_g = {1, 2, 3, 4};
i3 arr3[2];
bv4 barr[2];
Box box_g;
A2 a2_g;
template <auto V> struct S { static int f() { return (int)V.a[0][0]; } };
template <auto V> int f() { return (int)V[0]; }
template <auto V> int f2() { return (int)V[2]; }
template <auto V> int fb() { return (int)V.v[0]; }
template <auto V> int fm() { return (int)V.a[0][0][0]; }
template <const v4* P> int rp() { return (*P)[0]; }
template <const v4* P> struct R { static int g() { return (*P)[0]; } };
template <v4* P> struct Rm { static int g() { return (*P)[0]; } };
template <const i3* P> struct R3 { static int g() { return (*P)[0]; } };
template <const bv4* P> struct Rb { static int g() { return (int)(*P)[0]; } };
template <const v4& P> struct Ref { static int g() { return P[0]; } };
int run() {
  return f<v4{1, 2, 3, 4}>()
       + f<v4{0, 0, 0, 0}>()
       + f<v4{1, 2, 0, 0}>()
       + f<v4{-1, 0, 3, 0}>()
       + f<v4f{1.0f, -0.0f, 0.0f, 2.5f}>()
       + f<v4f{0.0f, 0.0f, 0.0f, 0.0f}>()
       + f<v4f{1.0f, 0.0f, 0.0f, -0.0f}>()
       + f2<ev4{1, 2, 3, 4}>()
       + f<bv4{true, false, true, false}>()
       + f<bv4{false, false, false, false}>()
       + f<v4s{1, 2, 0, 0}>()
       + fb<Box{v4{1, 2, 0, 0}}>()
       + fb<Box{v4{0, 0, 0, 0}}>()
       + S<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>::f()
       + S<A2{{{9, 2, 3, 4}, {4, 5, 6, 7}}}>::f()
       + S<A2{{{0, 0, 0, 0}, {0, 0, 0, 0}}}>::f()
       + S<A1{{{1, 2, 3}, {4, 5, 6}}}>::f()
       + S<A1{{{9, 2, 3}, {4, 5, 6}}}>::f()
       + S<A5{{{1, 2, 3, 4, 5}, {6, 7, 8, 9, 10}}}>::f()
       + S<B2{{{true, false, true, false}, {false, true, false, true}}}>::f()
       + S<B2{{{false, false, false, false}, {false, false, false, false}}}>::f()
       + S<B24{{{true}, {false, true}}}>::f()
       + fm<M2{{{{1, 2, 3, 4}, {5, 6, 7, 8}}, {{9, 10, 11, 12}, {13, 14, 15, 16}}}}>()
       + rp<&v_g>()
       + R<&arr[0]>::g()
       + R<&arr[1]>::g()
       + R<&arr[2]>::g()
       + Rm<&arr[0]>::g()
       + Rm<&arr[1]>::g()
       + R<&cv_g>::g()
       + Rm<&v_g>::g()
       + R<&v_g + 1>::g()
       + R<&box_g.v>::g()
       + R<&a2_g.a[0]>::g()
       + R<&a2_g.a[1]>::g()
       + R3<&arr3[0]>::g()
       + R3<&arr3[1]>::g()
       + R3<&arr3[2]>::g()
       + Rb<&barr[0]>::g()
       + Rb<&barr[1]>::g()
       + Rb<&barr[2]>::g()
       + Ref<arr[0]>::g()
       + Ref<arr[1]>::g()
       + Ref<cv_g>::g();
}
