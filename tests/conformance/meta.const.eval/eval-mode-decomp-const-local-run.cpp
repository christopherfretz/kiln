// [meta.const.eval], [expr.const]/4: block-scope structured-binding
// decompositions of reference type and tuple-like holding references are
// potentially constant variables whose constant initializers run manifestly
// even inside a non-manifest evaluation (WP-3795).
//@ expect: run
//@ stdout: 1 2 1 1 1 2 1 111 111 2
#include <cstddef>
#include <cstdio>
#include <tuple>
#include <type_traits>

struct P { int x, y; };
static constexpr P p1{1, 10};
static constexpr P p2{2, 20};
static P mp1{1, 10};
static P mp2{2, 20};
static constexpr int arr1[2] = {1, 10};
static constexpr int arr2[2] = {2, 20};

struct D {
  int v;
  constexpr ~D() {}
};

struct T { int x, y; };
namespace std {
template <> struct tuple_size<T> : integral_constant<size_t, 2> {};
template <> struct tuple_element<0, T> { using type = int; };
template <> struct tuple_element<1, T> { using type = int; };
}
template <size_t I>
constexpr const int &get(const T &t) {
  if constexpr (I == 0) return t.x;
  else return t.y;
}
static constexpr T t1{1, 10};
static constexpr T t2{2, 20};

struct TR { int x, y; };
namespace std {
template <> struct tuple_size<TR> : integral_constant<size_t, 2> {};
template <> struct tuple_element<0, TR> { using type = const int &; };
template <> struct tuple_element<1, TR> { using type = const int &; };
}
static constexpr int k1 = 111;
static constexpr int k2 = 222;
template <size_t I>
constexpr const int &get(const TR &) {
  return std::is_constant_evaluated() ? k1 : k2;
}
static constexpr TR tr1{1, 10};

constexpr int f_agg_ref() {
  const auto &[a, b] = std::is_constant_evaluated() ? p1 : p2;
  return a;
}
constexpr int f_agg_val() {
  const auto [a, b] = std::is_constant_evaluated() ? p1 : p2;
  return a;
}
constexpr int f_agg_mut_ref() {
  auto &[a, b] = std::is_constant_evaluated() ? mp1 : mp2;
  return &a == &mp1.x ? 1 : 2;
}
constexpr int f_arr_ref() {
  const auto &[a, b] = std::is_constant_evaluated() ? arr1 : arr2;
  return a;
}
constexpr int f_tup_ref() {
  const auto &[a, b] = std::is_constant_evaluated() ? t1 : t2;
  return a;
}
constexpr int f_tup_val() {
  const auto [a, b] = std::is_constant_evaluated() ? t1 : t2;
  return a;
}
constexpr int f_tup_comma_ref() {
  const auto &[a, b] = ((void)D{1}, std::is_constant_evaluated() ? t1 : t2);
  return a;
}
constexpr int f_tup_get_ref_ce_ref() {
  const auto &[a, b] = tr1;
  return a;
}
constexpr int f_tup_get_ref_ce_val() {
  const auto [a, b] = tr1;
  return a;
}
constexpr int f_agg_ref_dyn(int which) {
  const auto &[a, b] = which ? p1 : (std::is_constant_evaluated() ? p1 : p2);
  return a;
}

static_assert(f_agg_ref() == 1);
static_assert(f_agg_val() == 1);
static_assert(f_agg_mut_ref() == 1);
static_assert(f_arr_ref() == 1);
static_assert(f_tup_ref() == 1);
static_assert(f_tup_val() == 1);
static_assert(f_tup_comma_ref() == 1);
static_assert(f_tup_get_ref_ce_ref() == 111);
static_assert(f_tup_get_ref_ce_val() == 111);
static_assert(f_agg_ref_dyn(0) == 1);

int main() {
  volatile int vz = 0;
  int z = vz;
  std::printf("%d %d %d %d %d %d %d %d %d %d\n",
              f_agg_ref(), f_agg_val(), f_agg_mut_ref(), f_arr_ref(),
              f_tup_ref(), f_tup_val(), f_tup_comma_ref(),
              f_tup_get_ref_ce_ref(), f_tup_get_ref_ce_val(), f_agg_ref_dyn(z));
}
