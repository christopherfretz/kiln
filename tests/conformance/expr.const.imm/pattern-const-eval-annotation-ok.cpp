// [dcl.attr.annotation], [expr.const]/22: C++26 annotation operands parsed in
// a constant-evaluated context inside a template pattern record their calls in
// `ImmState::pattern_const_eval_calls` so instantiating dependent annotations
// does not recheck shared unselected `consteval` or escalated calls as
// standalone immediate invocations (WP-4927).
//@ expect: compile-ok
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P3394 annotations
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T>
struct [[=(sizeof(T) ? 1 : bad_ce())]] S {
  [[=(sizeof(T) ? 2 : (&bad_ce)())]] int x;
  [[=(sizeof(T) ? 3 : esc_int<int>())]] int m() { return x; }
  enum E { a [[=(sizeof(T) ? 4 : bad_ce())]] = 1 };
};

template <class T>
[[=(sizeof(T) ? 5 : bad_ce())]] int fn([[=(sizeof(T) ? 6 : (&bad_ce)())]] T v) {
  return static_cast<int>(v);
}

template <class T>
[[=(sizeof(T) ? 7 : esc_int<int>())]] int var = 1;

int main() {
  S<int> s{1};
  return s.m() + static_cast<int>(S<int>::a) + fn<int>(1) + var<int> - 4;
}
