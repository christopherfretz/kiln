// Mangled names and IR of specializations whose template argument is a GNU or
// clang vector value (`Xtl <vec-type> <lanes> EE`, trailing `+0` lanes dropped,
// as clang's `mangleValueInTemplateArg`), arrays of vectors inside class NTTPs,
// and pointer/reference NTTPs into vector arrays; conformance in
// tests/conformance/temp.arg.nontype/vector-argument-run.cpp. WP-3896.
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
template <auto V> struct S {};
template <auto V> int f() { return (int)V[0]; }
template <auto V> int f2() { return (int)V[2]; }
template <auto V> int fb() { return (int)V.v[0]; }
template <auto V> int fa() { return (int)V.a[0][0]; }
template <auto V> int fm() { return (int)V.a[0][0][0]; }
template <const v4* P> struct R {};
template <v4* P> struct Rm {};
template <const i3* P> struct R3 {};
template <const bv4* P> struct Rb {};
template <const v4& P> struct Ref {};
void use_s(S<v4{1, 2, 3, 4}>) {}
void use_ptrs(R<&arr[0]>, R<&arr[1]>, R<&arr[2]>, Rm<&arr[0]>, Rm<&arr[1]>,
              R<&cv_g>, Rm<&v_g>, R<&v_g + 1>, R<&box_g.v>, R<&a2_g.a[0]>,
              R<&a2_g.a[1]>, R3<&arr3[0]>, R3<&arr3[1]>, R3<&arr3[2]>,
              Rb<&barr[0]>, Rb<&barr[1]>, Rb<&barr[2]>, Ref<arr[0]>,
              Ref<arr[1]>, Ref<cv_g>) {}
int run() {
  use_s(S<v4{1, 2, 3, 4}>{});
  use_ptrs({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {},
           {}, {}, {});
  return f<v4{1, 2, 3, 4}>()
       + f<v4{0, 0, 0, 0}>()
       + f<v4{1, 2, 0, 0}>()
       + f<v4{-1, 0, 3, 0}>()
       + f<v4f{1.0f, -0.0f, 0.0f, 2.5f}>()
       + f<v4f{0.0f, 0.0f, 0.0f, 0.0f}>()
       + f<v4f{1.0f, 0.0f, 0.0f, 0.0f}>()
       + f<v4f{1.0f, 0.0f, 0.0f, -0.0f}>()
       + f2<ev4{1, 2, 3, 4}>()
       + f<bv4{true, false, true, false}>()
       + f<bv4{false, false, false, false}>()
       + f<v4s{1, 2, 0, 0}>()
       + fb<Box{v4{1, 2, 0, 0}}>()
       + fb<Box{v4{0, 0, 0, 0}}>()
       + fa<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>()
       + fa<A2{{{9, 2, 3, 4}, {4, 5, 6, 7}}}>()
       + fa<A2{{{0, 0, 0, 0}, {0, 0, 0, 0}}}>()
       + fa<A1{{{1, 2, 3}, {4, 5, 6}}}>()
       + fa<A1{{{9, 2, 3}, {4, 5, 6}}}>()
       + fa<A5{{{1, 2, 3, 4, 5}, {6, 7, 8, 9, 10}}}>()
       + fa<B2{{{true, false, true, false}, {false, true, false, true}}}>()
       + fa<B2{{{false, false, false, false}, {false, false, false, false}}}>()
       + fa<B24{{{true}, {false, true}}}>()
       + fm<M2{{{{1, 2, 3, 4}, {5, 6, 7, 8}}, {{9, 10, 11, 12}, {13, 14, 15, 16}}}}>();
}
