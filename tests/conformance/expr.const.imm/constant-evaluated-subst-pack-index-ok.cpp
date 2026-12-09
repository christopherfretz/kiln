// [expr.const]/22, [temp.pack.index]: pack-indexing index expressions are
// manifestly constant-evaluated during template substitution, so non-evaluated
// consteval or escalated immediate calls in shared or rebuilt subexpressions
// are not treated as immediate invocations (WP-4927).
//@ expect: compile-ok
//@ requires: clang>=22
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <int N> consteval int dep_bad() {
  const int* p = nullptr;
  return *p + N;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class... Ts>
using Pick_shared = Ts...[sizeof...(Ts) ? (true ? 0 : bad_ce()) : 0];

template <class... Ts>
using Pick_addr = Ts...[sizeof...(Ts) ? (true ? 0 : (&bad_ce)()) : 0];

template <class... Ts>
using Pick_esc = Ts...[sizeof...(Ts) ? (true ? 0 : esc_int<int>()) : 0];

template <class... Ts>
using Pick_dep = Ts...[sizeof...(Ts) ? (true ? 0 : dep_bad<sizeof...(Ts)>()) : 0];

template <class... Ts>
int pick_expr(Ts... xs) {
  return xs...[sizeof...(Ts) ? (true ? 0 : bad_ce()) : 0] +
         xs...[sizeof...(Ts) ? (true ? 0 : dep_bad<sizeof...(Ts)>()) : 0];
}

int main() {
  Pick_shared<int, double> p1 = 0;
  Pick_addr<int, double> p2 = 0;
  Pick_esc<int, double> p3 = 0;
  Pick_dep<int, double> p4 = 0;
  return p1 + p2 + p3 + p4 + pick_expr(1, 2) - 2;
}
