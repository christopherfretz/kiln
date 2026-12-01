// [temp.param]/7, [temp.arg.nontype]/1, [temp.type]/2: GNU/clang vector types
// (`vector_size`, `ext_vector_type`, including `bool` ext vectors) are valid
// non-type template parameter types from C++20. Substituted values work in
// constant evaluation and codegen, template-argument equivalence distinguishes
// differing lanes (including `-0.0f` vs `+0.0f`), and deduction works (WP-3896).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 3 7 2 5 1 10 1 0
#include <cstdio>

typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef short v4s __attribute__((vector_size(8)));
typedef int ev4 __attribute__((ext_vector_type(4)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
struct Box { v4 v; };

template <auto V> struct S { static constexpr auto val = V; };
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

// Constant evaluation of vector NTTP values (supported in both clang 19 and 22).
static_assert(doubled<ev4{1, 2, 3, 4}>().w == 8);
static_assert((S<ev4{1, 2, 3, 4}>::val + ev4{0, 0, 0, 0}).z == 3);
constexpr v4 cv = doubled<v4{1, 2, 3, 4}>();
constexpr v4s cvs = S<v4s{1, 2, 3, 4}>::val;
constexpr v4f cvf = S<v4f{1.0f, 2.5f, 3.0f, 4.0f}>::val;
constexpr bv4 cbv = S<bv4{true, false, true, false}>::val;

int main() {
  S<v4{1, 2, 3, 4}> s;
  printf("%d %d %d %d %d %d %d %d\n",
         get<v4{1, 2, 3, 4}>(2),
         ded(s) + 1,
         bool_cnt<bv4{true, false, true, false}>(),
         box_lane<Box{v4{1, 2, 5, 4}}>(),
         (int)cvf[0],
         ext_sum<ev4{1, 2, 3, 4}>(),
         (cv[3] == 8 && cvs[1] == 2) ? 1 : 0,
         cbv[1] ? 1 : 0);
}
