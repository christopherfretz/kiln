// [expr.prim.lambda.closure], [temp.inst]/7 (WP-3956): when instantiating a
// non-member variable template specialization's definition (immediately for
// `constexpr`, at end of TU otherwise), its pattern's declared type is
// re-substituted in the variable's own context (matching clang's
// `InstantiateVariableDefinition`). This claims the next namespace lambda
// number so subsequent `auto` variable templates (`d1` vs `d2`) do not collide
// across TUs, and gives file-scope specializations with closure-dependent
// declared types (`Box<decltype([]{})> counter<int>`) internal linkage so each
// TU keeps its own instance.
//@ std: c++20
//@ expect: run
//@ unit: Inputs/var-template-decltype-tu1.cpp
//@ unit: Inputs/var-template-decltype-tu2.cpp
//@ stdout: 10 99 13 99 1 1
extern "C" int printf(const char *, ...);
int run_deferred_tu1();
int run_deferred_tu2();
int run_constexpr_tu1();
int run_constexpr_tu2();
int bump_counter_tu1();
int bump_counter_tu2();

int main() {
  int a1 = run_deferred_tu1();
  int b1 = run_deferred_tu2();
  int a2 = run_constexpr_tu1();
  int b2 = run_constexpr_tu2();
  int c1 = bump_counter_tu1();
  int c2 = bump_counter_tu2();
  printf("%d %d %d %d %d %d\n", a1, b1, a2, b2, c1, c2);
  return (a1 == 10 && b1 == 99 && a2 == 13 && b2 == 99 && c1 == 1 && c2 == 1) ? 0 : 1;
}
