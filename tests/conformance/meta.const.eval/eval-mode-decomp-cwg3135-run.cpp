// [meta.const.eval], [expr.const.init]/4, CWG 3135: a tuple-like structured
// binding whose `get<I>` returns a prvalue declares a holding variable of type
// `T_i` (not a reference). When `T_i` is a `const` non-volatile integral or
// enumeration type, the holding variable is potentially-constant, so its
// constant initializer is manifestly constant-evaluated even inside a
// non-manifest evaluation (WP-3795).
//@ expect: run
//@ oracle: gcc
//@ stdout: 101 101 101 1
//@ xfail(clang): CWG3135: tuple-like holding variable has type const int (potentially-constant); clang 19/22 evaluate ambient
#include <cstddef>
#include <cstdio>
#include <tuple>
#include <type_traits>

struct TV { int x, y; };
namespace std {
template <> struct tuple_size<TV> : integral_constant<size_t, 2> {};
template <> struct tuple_element<0, TV> { using type = int; };
template <> struct tuple_element<1, TV> { using type = int; };
}
template <size_t I>
constexpr int get(const TV &t) {
  if constexpr (I == 0) return std::is_constant_evaluated() ? t.x + 100 : t.x;
  else return std::is_constant_evaluated() ? t.y + 100 : t.y;
}
static constexpr TV tv1{1, 10};

struct TVC { int x, y; };
namespace std {
template <> struct tuple_size<TVC> : integral_constant<size_t, 2> {};
template <> struct tuple_element<0, TVC> { using type = int; };
template <> struct tuple_element<1, TVC> { using type = int; };
}
template <size_t I>
constexpr int get(const TVC &) {
  return std::is_constant_evaluated() ? 101 : 1;
}
static constexpr TVC tvc1{1, 10};

constexpr int f_prval_ref() {
  const auto &[a, b] = tv1;
  static_assert(a == 101);
  return a;
}
// Not called from any static_assert: codegen alone folds the holding object.
constexpr int f_prval_ref_no_sa() {
  const auto &[a, b] = tv1;
  return a;
}
constexpr int f_prval_const_val() {
  const auto [a, b] = tvc1;
  static_assert(a == 101);
  return a;
}
constexpr int f_prval_val() {
  const auto [a, b] = tv1;
  return a;
}

static_assert(f_prval_ref() == 101);
static_assert(f_prval_const_val() == 101);
static_assert(f_prval_val() == 101);

int main() {
  std::printf("%d %d %d %d\n", f_prval_ref(), f_prval_ref_no_sa(),
              f_prval_const_val(), f_prval_val());
}
