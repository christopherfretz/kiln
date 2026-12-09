// [expr.const]/22: loop-hint pragma expressions parsed in a constant-evaluated
// context inside a template pattern record their calls in
// `ImmState::pattern_const_eval_calls` so substitution of dependent operands
// does not recheck shared unselected `consteval` or escalated calls as
// standalone immediate invocations (WP-4927).
//@ expect: compile-ok
//@ skip(clang): clang does not enter ConstantEvaluated for loop-hint pragma expressions
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T> struct A {
  int f(int n) {
    int s = 0;
    #pragma clang loop unroll_count(sizeof(T) ? 2 : bad_ce())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int g(int n) {
    int s = 0;
    #pragma unroll(sizeof(T) ? 2 : bad_ce())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int h(int n) {
    int s = 0;
    #pragma clang loop vectorize_width(sizeof(T) ? 2 : (&bad_ce)())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int k(int n) {
    int s = 0;
    #pragma clang loop interleave_count(sizeof(T) ? 2 : esc_int<int>())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
};

int main() {
  A<int> a;
  return a.f(3) + a.g(3) + a.h(3) + a.k(3) - 12;
}
