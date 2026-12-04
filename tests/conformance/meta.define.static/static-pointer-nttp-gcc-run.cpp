// [meta.define.static] (P3491R3), [temp.arg.nontype], [temp.type] (WP-4293):
// distinct constant-object pointers from `define_static_array`,
// `define_static_string`, `define_static_object`, and empty
// `reflect_constant_array` execute distinct specializations at run time,
// matching GCC 16.1.
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: run
//@ strict-diags
//@ stdout: 11 12 22
//@ stdout: 98 99 99 101 102
//@ stdout: 78 79 43 44 30 31
//@ stdout: 12 12 5 6
//@ stdout: 30 31
//@ stdout: 30 31
//@ stdout: 1
#include <array>
#include <cstdio>
#include <meta>
#include <span>
#include <string_view>

struct S {
  int x;
  int y;
};
struct Wrap {
  const int* p;
};

template <const int* P>
int f_sum2() {
  return P[0] + P[1];
}
template <const int* P>
int f_int_cnt() {
  static int c = 0;
  return *P + (++c);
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
template <const int* const* P>
int f_nested() {
  return P[0][0] + P[1][1];
}
template <Wrap W>
int f_wrap() {
  return W.p[0] + W.p[1];
}
template <const std::array<int, 0>* P>
int f_emp() {
  return P ? 1 : 0;
}

constexpr int p56[] = {5, 6};
constexpr int p66[] = {6, 6};
constexpr int a1[] = {10, 20};
constexpr int a2[] = {10, 21};
constexpr int a3[] = {10, 20};
constexpr S s1[] = {{1, 2}, {3, 4}};
constexpr S s2[] = {{1, 2}, {3, 5}};

constexpr auto sp56 = std::define_static_array(p56);
constexpr auto sp66 = std::define_static_array(p66);
constexpr auto sp1 = std::define_static_array(a1);
constexpr auto sp2 = std::define_static_array(a2);
constexpr auto sp3 = std::define_static_array(a3);
constexpr auto st1 = std::define_static_string("alpha");
constexpr auto st2 = std::define_static_string("beta");
constexpr auto st3 = std::define_static_string("alpha");
constexpr auto sv1 = std::define_static_string("d");
constexpr auto sv2 = std::define_static_string(std::string_view("d\0", 2));
constexpr auto so_cls1 = std::define_static_object(S{7, 8});
constexpr auto so_cls2 = std::define_static_object(S{7, 9});
constexpr auto so_int1 = std::define_static_object(42);
constexpr auto so_int2 = std::define_static_object(43);
constexpr auto so_arr1 = std::define_static_object(a1);
constexpr auto so_arr2 = std::define_static_object(a2);
constexpr auto ss1 = std::define_static_array(s1);
constexpr auto ss2 = std::define_static_array(s2);
constexpr const int* dag1_src[] = {sp1.data(), sp1.data()};
constexpr const int* dag2_src[] = {sp1.data(), sp2.data()};
constexpr auto dag1 = std::define_static_array(dag1_src);
constexpr auto dag2 = std::define_static_array(dag2_src);
constexpr auto r_emp = std::meta::reflect_constant_array(std::span<const int>{});
constexpr auto p_emp = &std::meta::extract<const std::array<int, 0>&>(r_emp);

int main() {
  std::printf("%d %d %d\n", f_sum2<sp56.data()>(), f_sum2<sp66.data()>(),
              f_int_cnt<sp1.data()>() + f_int_cnt<sp3.data()>() - 1);
  // st1 and st3 share one specialization (one counter): sequence the calls,
  // since the evaluation order of function arguments is unspecified (GCC
  // evaluates them right to left on x86_64).
  int c1 = f_str_cnt<st1>();
  int c2 = f_str_cnt<st2>();
  int c3 = f_str_cnt<st3>();
  int c4 = f_str_cnt<sv1>();
  int c5 = f_str_cnt<sv2>() + 1;
  std::printf("%d %d %d %d %d\n", c1, c2, c3, c4, c5);
  std::printf("%d %d %d %d %d %d\n", f_s<so_cls1>(), f_s<so_cls2>(), f_int_cnt<so_int1>(),
              f_int_cnt<so_int2>(), f_arr_ptr<so_arr1>(), f_arr_ptr<so_arr2>());
  std::printf("%d %d %d %d\n", f_s<ss1.data()>(), f_s<ss2.data()>(), f_int_cnt<&ss1.data()[1].y>(),
              f_int_cnt<&ss2.data()[1].y>());
  std::printf("%d %d\n", f_nested<dag1.data()>(), f_nested<dag2.data()>());
  std::printf("%d %d\n", f_wrap<Wrap{sp1.data()}>(), f_wrap<Wrap{sp2.data()}>());
  std::printf("%d\n", f_emp<p_emp>());
  return 0;
}
