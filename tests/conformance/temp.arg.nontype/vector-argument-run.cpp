// [temp.param]/7, [temp.arg.nontype]/1, [temp.type]/2: GNU/clang vector types
// (`vector_size`, `ext_vector_type`, including `bool` ext vectors) are valid
// non-type template parameter types from C++20. Substituted values work in
// constant evaluation and codegen, template-argument equivalence distinguishes
// differing lanes (including `-0.0f` vs `+0.0f`), and deduction works (WP-3896).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 3 7 2 5 1 10 1 0 | 1 9 6 1 9 6 1 0 1 16 | 11 21 31 41 1 0 11 21
#include <cstdio>

typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef short v4s __attribute__((vector_size(8)));
typedef int i3 __attribute__((ext_vector_type(3)));
typedef int ev4 __attribute__((ext_vector_type(4)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
typedef bool bv24 __attribute__((ext_vector_type(24)));
struct Box { v4 v; };
struct A2 { v4 a[2]; };
struct A1 { i3 a[2]; };
struct B2 { bv4 a[2]; };
struct B24 { bv24 a[2]; };
struct M2 { v4 a[2][2]; };

v4 arr[2] = {{11, 12, 13, 14}, {21, 22, 23, 24}};
i3 arr3[2] = {{31, 32, 33}, {41, 42, 43}};
bv4 barr[2] = {{true, false, false, false}, {false, true, false, false}};

template <auto V> struct S { static constexpr auto val = V; };
template <auto V> struct SA {
  static int f() { return (int)V.a[0][0]; }
  static int second(int i) { return (int)V.a[1][i]; }
};
template <auto V> struct SM { static int last() { return V.a[1][1][3]; } };
template <const v4* P> struct R { static int g() { return (*P)[0]; } };
template <const i3* P> struct R3 { static int g() { return (*P)[0]; } };
template <const bv4* P> struct Rb { static int g() { return (int)(*P)[0]; } };
template <const v4& P> struct Ref { static int g() { return P[0]; } };
template <auto V> int get(int i) { return V[i]; }
template <auto V> constexpr auto doubled() { return V + V; }
template <v4 V> int ded(S<V>) { return V[1] + V[3]; }
template <ev4 V> int ext_sum() { return V.x + V.y + V.z + V.w; }
template <bv4 V> int bool_cnt() { return (int)V[0] + (int)V[1] + (int)V[2] + (int)V[3]; }
template <Box B> int box_lane() { return B.v[2]; }

static_assert(__is_same(S<v4{1, 2, 3, 4}>, S<v4{1, 2, 3, 4}>));
static_assert(!__is_same(S<v4{1, 2, 3, 4}>, S<v4{1, 2, 3, 5}>));
static_assert(__is_same(S<v4f{1.0f, -0.0f, 0.0f, 2.5f}>, S<v4f{1.0f, -0.0f, 0.0f, 2.5f}>));
static_assert(!__is_same(S<v4f{-0.0f, 0.0f, 0.0f, 0.0f}>, S<v4f{0.0f, 0.0f, 0.0f, 0.0f}>));
static_assert(__is_same(S<bv4{true, false, true, false}>, S<bv4{true, false, true, false}>));
static_assert(!__is_same(S<bv4{true, false, true, false}>, S<bv4{true, false, false, false}>));
static_assert(!__is_same(SA<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>, SA<A2{{{9, 2, 3, 4}, {4, 5, 6, 7}}}>));
static_assert(!__is_same(SA<A1{{{1, 2, 3}, {4, 5, 6}}}>, SA<A1{{{9, 2, 3}, {4, 5, 6}}}>));
static_assert(!__is_same(R<&arr[0]>, R<&arr[1]>));

// Constant evaluation of vector NTTP values (supported in both clang 19 and 22).
static_assert(doubled<ev4{1, 2, 3, 4}>().w == 8);
static_assert((S<ev4{1, 2, 3, 4}>::val + ev4{0, 0, 0, 0}).z == 3);
constexpr v4 cv = doubled<v4{1, 2, 3, 4}>();
constexpr v4s cvs = S<v4s{1, 2, 3, 4}>::val;
constexpr v4f cvf = S<v4f{1.0f, 2.5f, 3.0f, 4.0f}>::val;
constexpr bv4 cbv = S<bv4{true, false, true, false}>::val;

int main() {
  S<v4{1, 2, 3, 4}> s;
  printf("%d %d %d %d %d %d %d %d | %d %d %d %d %d %d %d %d %d %d | %d %d %d %d %d %d %d %d\n",
         get<v4{1, 2, 3, 4}>(2),
         ded(s) + 1,
         bool_cnt<bv4{true, false, true, false}>(),
         box_lane<Box{v4{1, 2, 5, 4}}>(),
         (int)cvf[0],
         ext_sum<ev4{1, 2, 3, 4}>(),
         (cv[3] == 8 && cvs[1] == 2) ? 1 : 0,
         cbv[1] ? 1 : 0,
         SA<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>::f(),
         SA<A2{{{9, 2, 3, 4}, {4, 5, 6, 7}}}>::f(),
         SA<A2{{{1, 2, 3, 4}, {4, 5, 6, 7}}}>::second(2),
         SA<A1{{{1, 2, 3}, {4, 5, 6}}}>::f(),
         SA<A1{{{9, 2, 3}, {4, 5, 6}}}>::f(),
         SA<A1{{{1, 2, 3}, {4, 5, 6}}}>::second(2),
         SA<B2{{{true, false, true, false}, {false, true, false, true}}}>::f(),
         SA<B2{{{false, true, false, true}, {true, false, true, false}}}>::f(),
         SA<B24{{{true}, {false, true}}}>::second(1),
         SM<M2{{{{1, 2, 3, 4}, {5, 6, 7, 8}}, {{9, 10, 11, 12}, {13, 14, 15, 16}}}}>::last(),
         R<&arr[0]>::g(),
         R<&arr[1]>::g(),
         R3<&arr3[0]>::g(),
         R3<&arr3[1]>::g(),
         Rb<&barr[0]>::g(),
         Rb<&barr[1]>::g(),
         Ref<arr[0]>::g(),
         Ref<arr[1]>::g());
}
