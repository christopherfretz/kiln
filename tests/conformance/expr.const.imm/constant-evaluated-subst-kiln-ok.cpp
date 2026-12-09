// [expr.const]/22: dependent array bounds and C99 array designators are parsed
// and substituted in a constant-evaluated context in kiln, so non-evaluated
// consteval or escalated immediate calls in shared or rebuilt subexpressions
// are not treated as immediate invocations (WP-4927).
//@ expect: compile-ok
//@ args: -Wno-c99-designator
//@ skip(clang): clang does not enter ConstantEvaluated for array bounds or C99 array designators
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> consteval int dep_bad(T) {
  const int* p = nullptr;
  return *p;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T> struct A_bounds {
  int a[sizeof(T) ? 2 : bad_ce()];
  int b[sizeof(T) ? 2 : (&bad_ce)()];
  int c[sizeof(T) ? 2 : esc_int<int>()];
  int d[sizeof(T) ? 2 : dep_bad(T{})];
};

template <class T>
using Arr_alias = int[sizeof(T) ? 2 : bad_ce()];

template <class T>
using Arr_alias_dep = int[sizeof(T) ? 2 : dep_bad(T{})];

template <class T> int f_local_arr() {
  int m[2][sizeof(T) ? 3 : bad_ce()] = {};
  int n[2][sizeof(T) ? 3 : dep_bad(T{})] = {};
  return m[0][0] + n[0][0];
}

template <class T> int f_desig() {
  int a[4] = {
      [sizeof(T) ? (true ? 1 : bad_ce()) : 1] = 2,
      [sizeof(T) ? (true ? 2 : (&bad_ce)()) : 2] = 3,
      [sizeof(T) ? (true ? 3 : esc_int<int>()) : 3] = 4,
  };
  int b[4] = {
      [sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1] = 5,
  };
  return a[1] + a[2] + a[3] + b[1];
}

int main() {
  A_bounds<int> ab{};
  Arr_alias<int> aa{};
  Arr_alias_dep<int> aad{};
  return ab.a[0] + aa[0] + aad[0] + f_local_arr<int>() + f_desig<int>() - 14;
}
