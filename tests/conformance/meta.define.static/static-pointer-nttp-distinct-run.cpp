// [meta.define.static] (P3491R3), [temp.arg.nontype], [temp.type] (WP-4293):
// distinct constant-object pointers (`define_static_array`,
// `define_static_string`, `define_static_object`, `reflect_constant_array` +
// `extract`) used as non-type template arguments must mangle distinctly as
// Itanium `_ZTA` template parameter objects (not collide on `XLi0EE`), so
// each distinct object executes its own specialization while equal-content
// objects share one specialization.
//@ args: -freflection -I tests/support
//@ skip(clang): clang 19 does not implement P2996 reflection
//@ expect: run
//@ strict-diags
//@ stdout: 11 12 13
//@ stdout: 21 20
//@ stdout: 98 99 99 1
//@ stdout: 78 79 43 44 30 31
//@ stdout: 120 121
//@ stdout: 12 12 5 6
//@ stdout: 1 2
//@ stdout: 30 31
//@ stdout: 30 31
//@ stdout: 77 99
//@ stdout: 11 12 13 14
#include "kiln_meta.h"
extern "C" int printf(const char*, ...);

struct S {
  int x;
  int y;
};
union U {
  int a;
  int b;
};
struct Wrap {
  const int* p;
};
namespace {
struct Local {
  int v;
};
}  // namespace
static int internal_var = 99;

template <const int* P>
int f_sum2() {
  return P[0] + P[1];
}
template <const int* P>
int f_int_cnt() {
  static int c = 0;
  return *P + (++c);
}
template <const int* P>
int f_end() {
  return P[-1];
}
template <const char* P>
int f_str_cnt() {
  static int c = 0;
  return static_cast<unsigned char>(*P) + (++c);
}
template <const S* P>
int f_s() {
  return P->x * 10 + P->y;
}
template <const int (*P)[2]>
int f_arr_ptr() {
  return (*P)[0] + (*P)[1];
}
template <const int (&R)[2]>
int f_arr_ref() {
  return R[0] * 10 + R[1];
}
template <const int* const* P>
int f_nested() {
  return P[0][0] + P[1][1];
}
template <Wrap W>
int f_wrap() {
  return W.p[0] + W.p[1];
}
template <const Local* P>
int f_local() {
  return P->v;
}
template <const int* const* P>
int f_internal_elem() {
  return **P;
}
template <std::meta::info R>
int f_info_id() {
  static int base = 10;
  return ++base;
}

constexpr int p56[] = {5, 6};
constexpr int p66[] = {6, 6};
constexpr int a1[] = {10, 20};
constexpr int a2[] = {10, 21};
constexpr int a3[] = {10, 20};
constexpr S s1[] = {{1, 2}, {3, 4}};
constexpr S s2[] = {{1, 2}, {3, 5}};
constexpr U us[] = {{.a = 1}, {.b = 2}};
constexpr Local loc_arr[] = {{77}};
constexpr const int* int_ptrs[] = {&internal_var};

constexpr auto sp56 = std::define_static_array(p56);
constexpr auto sp66 = std::define_static_array(p66);
constexpr auto sp1 = std::define_static_array(a1);
constexpr auto sp2 = std::define_static_array(a2);
constexpr auto sp3 = std::define_static_array(a3);
constexpr auto st1 = std::define_static_string("alpha");
constexpr auto st2 = std::define_static_string("beta");
constexpr auto st3 = std::define_static_string("alpha");
constexpr auto st_empty = std::define_static_string("");
constexpr auto so_cls1 = std::define_static_object(S{7, 8});
constexpr auto so_cls2 = std::define_static_object(S{7, 9});
constexpr auto so_int1 = std::define_static_object(42);
constexpr auto so_int2 = std::define_static_object(43);
constexpr auto so_arr1 = std::define_static_object(a1);
constexpr auto so_arr2 = std::define_static_object(a2);
constexpr auto ss1 = std::define_static_array(s1);
constexpr auto ss2 = std::define_static_array(s2);
constexpr auto su = std::define_static_array(us);
constexpr const int* dag1_src[] = {sp1.data(), sp1.data()};
constexpr const int* dag2_src[] = {sp1.data(), sp2.data()};
constexpr auto dag1 = std::define_static_array(dag1_src);
constexpr auto dag2 = std::define_static_array(dag2_src);
constexpr auto sloc = std::define_static_array(loc_arr);
constexpr auto sint = std::define_static_array(int_ptrs);

constexpr auto r_a1 = std::meta::reflect_constant_array(a1);
constexpr auto r_a2 = std::meta::reflect_constant_array(a2);
constexpr auto r_s1 = std::meta::reflect_constant_string("alpha");
constexpr auto r_s2 = std::meta::reflect_constant_string("beta");

int main() {
  // Distinct arrays execute distinct specializations; equal arrays share one.
  printf("%d %d %d\n", f_sum2<sp56.data()>(), f_sum2<sp66.data()>(),
         f_int_cnt<sp1.data()>() + f_int_cnt<sp3.data()>() - 10);
  // Element offset and past-the-end pointers.
  printf("%d %d\n", f_int_cnt<sp1.data() + 1>(), f_end<sp1.data() + 2>());
  // Distinct, equal, and empty static strings ('a'=97, 'b'=98).
  printf("%d %d %d %d\n", f_str_cnt<st1>(), f_str_cnt<st2>(), f_str_cnt<st3>(),
         f_str_cnt<st_empty>());
  // define_static_object: class, scalar, array.
  printf("%d %d %d %d %d %d\n", f_s<so_cls1>(), f_s<so_cls2>(), f_int_cnt<so_int1>(),
         f_int_cnt<so_int2>(), f_arr_ptr<so_arr1>(), f_arr_ptr<so_arr2>());
  // Reference to constant array.
  printf("%d %d\n", f_arr_ref<std::meta::extract<const int (&)[2]>(r_a1)>(),
         f_arr_ref<std::meta::extract<const int (&)[2]>(r_a2)>());
  // Struct arrays and member subobject pointers.
  printf("%d %d %d %d\n", f_s<ss1.data()>(), f_s<ss2.data()>(), f_int_cnt<&ss1.data()[1].y>(),
         f_int_cnt<&ss2.data()[1].y>());
  // Union element subobject pointers.
  printf("%d %d\n", f_int_cnt<&su.data()[0].a>() - 1, f_int_cnt<&su.data()[1].b>() - 1);
  // Nested DAG of constant-object pointers.
  printf("%d %d\n", f_nested<dag1.data()>(), f_nested<dag2.data()>());
  // Class NTTP wrapping constant-object pointer.
  printf("%d %d\n", f_wrap<Wrap{sp1.data()}>(), f_wrap<Wrap{sp2.data()}>());
  // Internal-linkage element type and internal pointer element.
  printf("%d %d\n", f_local<sloc.data()>(), f_internal_elem<sint.data()>());
  // Reflection NTTPs for constant arrays and strings are distinct.
  printf("%d %d %d %d\n", f_info_id<r_a1>(), f_info_id<r_a2>() + 1, f_info_id<r_s1>() + 2,
         f_info_id<r_s2>() + 3);
  return 0;
}
