// Expressions that hold a source location without being one, in default
// arguments and default member initializers: X(name, value, expression).
// They are written on a line below 512 and used on line 1023. LINE and
// FUNC are the source location's line and function name.
#ifndef USE_FOLD_FORMS_H
#define USE_FOLD_FORMS_H
#include <source_location>
#include <cstdio>
struct Q { int v; };
struct A6 { int v[6]; };
constexpr int nest(int x = LINE < 512 ? 1 : 2) { return x; }
constexpr int nest_bits(int x = __builtin_popcount(LINE)) { return x; }
constexpr int same(int x) { return x; }
// The first and the fourth element of an array of four.
template <class T> constexpr int last(T *p) {
  int v = p[0] + p[3];
  delete[] p;
  return v;
}
#define FORMS(X) \
  X(cond, 2, LINE < 512 ? 1 : 2) \
  X(cond_class, 2, (LINE < 512 ? Q{1} : Q{2}).v) \
  X(cond_call, 2, LINE < 512 ? same(1) : same(2)) \
  X(land, 1, LINE > 512 && LINE < 2000) \
  X(lor, 0, LINE < 512 || LINE > 2000) \
  X(land_cond, 2, LINE > 512 && LINE < 2000 ? 2 : 1) \
  X(lnot, 1, !(LINE < 512)) \
  X(compare, 0, LINE < 512) \
  X(arith, 2047, LINE * 2 + 1) \
  X(popcount, 10, __builtin_popcount(LINE)) \
  X(clz, 22, __builtin_clz(LINE)) \
  X(strlen, 1, __builtin_strlen(FUNC) != 0) \
  X(strlen_cond, 2, __builtin_strlen(FUNC) ? 2 : 1) \
  X(cast_char, 255, (unsigned char)LINE) \
  X(cast_double, 511, (int)((double)LINE / 2)) \
  X(comma, 2, ((void)0, LINE < 512 ? 1 : 2)) \
  X(expect, 2, __builtin_expect(LINE < 512, 0) ? 1 : 2) \
  X(argument, 2, same(LINE < 512 ? 1 : 2)) \
  X(nested, 2, nest()) \
  X(nested_popcount, 10, nest_bits()) \
  X(lambda, 7, [] { return 7; }() + (LINE < 512)) \
  X(lambda_default, 2, [](int x = LINE < 512 ? 1 : 2) { return x; }()) \
  X(array_cond, 2, A6{{0, LINE < 512 ? 1 : 2, 0, 0, 0, 0}}.v[1]) \
  X(array_popcount, 10, A6{{0, __builtin_popcount(LINE), 0, 0, 0, 0}}.v[1]) \
  X(new_more, 7, last(new int[LINE < 512 ? 2 : 4]{7, 8})) \
  X(new_fewer, 7, last(new int[LINE < 512 ? 6 : 4]{7, 8})) \
  X(new_string, 97, last(new char[LINE < 512 ? 2 : 4]{"a"}))
#define DEFINE(name, value, ...) \
  struct Ag_##name { int v = __VA_ARGS__; }; \
  struct Co_##name { int v = __VA_ARGS__; constexpr Co_##name(); }; \
  constexpr int da_##name(int v = __VA_ARGS__) { return v; } \
  struct Ne_##name { int v = da_##name(); };
#define CONSTRUCTOR(name, value, ...) constexpr Co_##name::Co_##name() {}
#define USE(name, value, ...) \
  { CE Ag_##name v{}; check(#name " aggregate", v.v, value); } \
  { CE Co_##name v; check(#name " constructor", v.v, value); } \
  { CE int v = da_##name(); check(#name " default argument", v, value); } \
  { CE Ne_##name v{}; check(#name " both", v.v, value); }
FORMS(DEFINE)
#line 1023
FORMS(CONSTRUCTOR)
static int rows, wrong;
static void check(const char *name, int got, int want) {
  ++rows;
  if (got != want) {
    ++wrong;
    std::printf("%s: %d, expected %d\n", name, got, want);
  }
}
static void report(const char *mode) {
  std::printf("%d %s, %d wrong\n", rows, mode, wrong);
  rows = wrong = 0;
}
#define CE constexpr
static void constants() {
#line 1023
  FORMS(USE)
}
#undef CE
#define CE
static void run_time() {
#line 1023
  FORMS(USE)
}
int main() {
  constants();
  report("constants");
  run_time();
  report("run-time values");
}
#endif
