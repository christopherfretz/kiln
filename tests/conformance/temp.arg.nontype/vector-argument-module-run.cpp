// BMI round-trip for vector-typed NTTPs (WP-3896).
//@ std: c++20
//@ expect: run
//@ module: vector_nttp=Inputs/vector-nttp.cppm
//@ stdout: 3 1 1
#include <cstdio>
import vector_nttp;
static_assert(__is_same(decltype(g_box), VecBox<v4{1, 2, 3, 4}>));
static_assert(!__is_same(decltype(g_box), VecBox<v4{1, 2, 3, 5}>));
int main() {
  printf("%d %d %d\n", lane<v4{1, 2, 3, 4}>(2),
         (int)VecBox<bv4{true, false, true, false}>::val[2],
         VecBox<v4{1, 2, 3, 4}>::val[0]);
}
