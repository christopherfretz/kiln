// [meta.const.eval], [expr.const], [stmt.if]/4: manifestly constant-evaluated
// contexts reached inside a non-manifest evaluation (including re-run block-scope
// constexpr locals and constant-initialized block-scope const locals) keep the
// manifest flag true and restore the ambient flag on exit (WP-3795,
// docs/design/expr-eval.md §8.3).
//@ expect: run
//@ stdout: 1 0 0 220 52 152 12 12 12 12 12 1302 1713 132 132 17 17 2 3112 372 11 9 1 0
#include <cstdio>
#include <type_traits>

// Direct, 1-hop, and 2-hop is_constant_evaluated
constexpr bool ice_1() { return std::is_constant_evaluated(); }
constexpr bool ice_2() { return ice_1(); }
constexpr bool bice_1() { return __builtin_is_constant_evaluated(); }
constexpr bool bice_2() { return bice_1(); }

// if consteval / if !consteval directly and in a called function
constexpr int if_ce() {
  if consteval { return 10; } else { return 20; }
}
constexpr int if_not_ce() {
  if !consteval { return 200; } else { return 100; }
}
constexpr int if_ce_caller() { return if_ce() + if_not_ce(); }

// consteval in root, in called function, and escalated function template
consteval int imm_fn() { return std::is_constant_evaluated() ? 5 : 6; }
constexpr int calls_imm() { return imm_fn() * 10 + (std::is_constant_evaluated() ? 1 : 2); }
template <class T> constexpr T escalated(T x) { return imm_fn() + x; }
constexpr int calls_escalated() {
  return escalated(10) * 10 + (std::is_constant_evaluated() ? 1 : 2);
}

// Block-scope constexpr locals: scalar (materialized) + re-run kinds
struct M { mutable int k; bool v; };
constexpr bool repro_f() {
  constexpr M m{0, std::is_constant_evaluated()};
  return m.v;
}
constexpr int mat_scalar() {
  constexpr bool c = std::is_constant_evaluated();
  return (c ? 10 : 20) + (std::is_constant_evaluated() ? 1 : 2);
}
constexpr int rerun_ref() {
  static constexpr int a = 10, b = 20;
  constexpr const int &r = std::is_constant_evaluated() ? a : b;
  return r + (std::is_constant_evaluated() ? 1 : 2);
}
constexpr int rerun_mutable() {
  constexpr M m{0, std::is_constant_evaluated()};
  return (m.v ? 10 : 20) + (std::is_constant_evaluated() ? 1 : 2);
}
struct V {
  bool v;
  constexpr explicit V(bool b) : v(b) {}
  constexpr virtual int kind() const { return v ? 10 : 20; }
};
constexpr int rerun_vptr() {
  constexpr V o{std::is_constant_evaluated()};
  return o.kind() + (std::is_constant_evaluated() ? 1 : 2);
}
struct MP { int a; int b; };
constexpr int rerun_mptr() {
  constexpr int MP::*p = std::is_constant_evaluated() ? &MP::a : &MP::b;
  MP s{10, 20};
  return s.*p + (std::is_constant_evaluated() ? 1 : 2);
}

// [meta.const.eval] block-scope const locals (constant-initialized vs ambient)
enum E { EA = 13, EB = 17 };
constexpr int nm_pair() {
  const int n = std::is_constant_evaluated() ? 13 : 17;
  int m = std::is_constant_evaluated() ? 1 : 2;
  return n * 100 + m;
}
constexpr int const_param_pair(int x) {
  const int n = std::is_constant_evaluated() ? x : 17;
  const int k = std::is_constant_evaluated() ? 13 : x;
  return n * 100 + k;
}
constexpr int const_enum_local() {
  const E e = std::is_constant_evaluated() ? EA : EB;
  return static_cast<int>(e) * 10 + (std::is_constant_evaluated() ? 1 : 2);
}
constexpr int const_ref_static() {
  static constexpr int a = 13, b = 17;
  const int &r = std::is_constant_evaluated() ? a : b;
  return r * 10 + (std::is_constant_evaluated() ? 1 : 2);
}
constexpr int const_ref_local() {
  int a = 13, b = 17;
  const int &r = std::is_constant_evaluated() ? a : b;
  return r;
}
constexpr int const_ref_param(const int &x) {
  static constexpr int b = 17;
  const int &r = std::is_constant_evaluated() ? x : b;
  return r;
}
constexpr int const_double_local() {
  const double d = std::is_constant_evaluated() ? 1.0 : 2.0;
  return static_cast<int>(d);
}

// Manifest nested in non-manifest nested in manifest
struct MN { mutable int k; int v; };
constexpr int inner_rerun() {
  int a = ice_1() ? 1 : 2;
  constexpr MN inner{0, ice_1() ? 10 : 20};
  int b = ice_1() ? 100 : 200;
  return a + inner.v + b;
}
constexpr int outer_rerun() {
  int before = ice_1() ? 1 : 2;
  constexpr MN outer{0, inner_rerun()};
  int after = ice_1() ? 1000 : 2000;
  return before + outer.v * 10 + after;
}

// Template argument and array bound inside a called function
template <int N> struct Tag { static constexpr int value = N; };
constexpr int tpl_and_arr() {
  int arr[std::is_constant_evaluated() ? 3 : 5] = {};
  int t = Tag<std::is_constant_evaluated() ? 7 : 9>::value;
  return static_cast<int>(sizeof(arr) / sizeof(int)) * 100 + t * 10 +
         (std::is_constant_evaluated() ? 1 : 2);
}

// Globals
constexpr int ce_global = std::is_constant_evaluated() ? 11 : 22;
int nonconst_global = 7;
const int failed_const_global = std::is_constant_evaluated() ? nonconst_global : 9;

// Static-storage vs automatic initializer (design §3.6)
template <class T> constexpr bool g() { return true; }
bool b_repro = repro_f();
bool b_static = ice_1() && g<int>();

// Manifest verification
static_assert(ice_1() && ice_2() && bice_1() && bice_2());
static_assert(if_ce_caller() == 110);
static_assert(imm_fn() == 5 && calls_imm() == 51 && escalated(10) == 15 && calls_escalated() == 151);
static_assert(repro_f());
static_assert(mat_scalar() == 11 && rerun_ref() == 11 && rerun_mutable() == 11 &&
              rerun_vptr() == 11 && rerun_mptr() == 11);
static_assert(nm_pair() == 1301 && const_param_pair(5) == 513 && const_enum_local() == 131);
static_assert(const_ref_static() == 131 && const_ref_local() == 13 &&
              const_ref_param(5) == 5 && const_double_local() == 1);
static_assert(outer_rerun() == 2111 && tpl_and_arr() == 371 && ce_global == 11);

int main() {
  // Exercise both runtime calls and non-manifest fold sites.
  bool local_repro = repro_f();
  int repro_ok = (b_repro && local_repro) ? 1 : 0;
  int direct_ice = (std::is_constant_evaluated() || __builtin_is_constant_evaluated() ||
                    ice_1() || ice_2() || bice_1() || bice_2())
                       ? 1
                       : 0;
  int fold_if = (if_ce() == 10 || if_not_ce() == 100) ? 1 : 0;
  bool b_auto = ice_1() && g<int>();
  volatile int vx = 5;
  int x = vx;
  std::printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
              repro_ok, direct_ice, fold_if, if_ce_caller(), calls_imm(), calls_escalated(),
              mat_scalar(), rerun_ref(), rerun_mutable(), rerun_vptr(), rerun_mptr(),
              nm_pair(), const_param_pair(x), const_enum_local(), const_ref_static(),
              const_ref_local(), const_ref_param(x), const_double_local(),
              outer_rerun(), tpl_and_arr(), ce_global, failed_const_global,
              (int)b_static, (int)b_auto);
}
