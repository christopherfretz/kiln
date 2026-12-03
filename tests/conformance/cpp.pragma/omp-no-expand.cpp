// [cpp.pragma]/1: without '-fopenmp', '#pragma omp' and '_Pragma("omp ...")'
// do NOT macro-expand operands (so '__COUNTER__' and other macros have no
// side effects) and are silently ignored even under -Wunknown-pragmas. WP-4111.
//@ expect: compile-ok
//@ args: -Wunknown-pragmas
//@ strict-diags
#define N 4
#define CNT __COUNTER__
constexpr int before = __COUNTER__;
#pragma omp parallel num_threads(N)
#pragma omp parallel num_threads(CNT)
_Pragma("omp parallel num_threads(N)")
_Pragma("omp parallel num_threads(CNT)")
#pragma omp simd
constexpr int after = __COUNTER__;
static_assert(after == before + 1);
