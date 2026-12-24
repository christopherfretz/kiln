// Expressions that hold a source location without being one, in default
// arguments and default member initializers: X(name, value, expression).
// They are written on a line below 512 and used on line 1023. LINE and
// FUNC are the source location's line and function name.
#ifndef USE_FOLD_FORMS_H
#define USE_FOLD_FORMS_H
#include <source_location>
#include <cstdio>
#include <cstring>
struct Q { int v; };
struct A6 { int v[6]; };
constexpr int nest(int x = LINE < 512 ? 1 : 2) { return x; }
constexpr int nest_bits(int x = __builtin_popcount(LINE)) { return x; }
constexpr int same(int x) { return x; }
struct Member { int v = LINE; };
struct Six { int v[6] = {1, 2, 3, 4, 5, LINE}; };
struct Two { Six s[2]; };
constexpr int values[2] = {1, 2};
volatile int zero = 0, one = 1;
int calls;
int called() { ++calls; return 7; }
int with_calls(int v) { int n = calls; calls = 0; return 10 * n + v; }
int *null;
char buffer[64];
__attribute__((noinline)) int size(const void *const p __attribute__((pass_object_size(0)))) {
  return (int)__builtin_object_size(p, 0);
}
constexpr _Complex int parts[2] = {{1, 10}, {2, 20}};
int sum(_Complex int c) { return 100 * __real__ c + __imag__ c; }
_Atomic(int) atomic;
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
  X(new_string, 97, last(new char[LINE < 512 ? 2 : 4]{"a"})) \
  X(member, 2, Member{}.v < 512 ? 1 : 2) \
  X(member_array, 1023, Two{{{}, {}}}.s[1].v[5]) \
  X(offset, 8, (int)__builtin_offsetof(Six, v[LINE < 512 ? 1 : 2]))
// The same for what is no constant expression, at run time only: a library
// function, a pass_object_size argument, a conditional whose arms are
// both folded or (arm_call, arm_read) not, an _Atomic object's initializer.
#define RUN_FORMS(X) \
  X(library, 4, (int)strlen(LINE < 512 ? "ab" : "abcd")) \
  X(object_size, 56, size(buffer + (LINE < 512 ? 0 : 8))) \
  X(arm_call, 0, with_calls(zero ? (LINE < 512 ? 1 : called()) : 0)) \
  X(arm_read, 0, zero ? (LINE < 512 ? 1 : *null) : 0) \
  X(arm_element, 2, one ? values[LINE < 512 ? 0 : 1] : 9) \
  X(arm_member, 1023, one ? Q{LINE}.v : 9) \
  X(arm_complex, 220, sum(one ? parts[LINE < 512 ? 0 : 1] : parts[0] + parts[1])) \
  X(atomic, 10, (__c11_atomic_init(&atomic, __builtin_popcount(LINE)), __c11_atomic_load(&atomic, 5)))
#define DEFINE_AS(CE, name, ...) \
  struct Ag_##name { int v = __VA_ARGS__; }; \
  struct Co_##name { int v = __VA_ARGS__; CE Co_##name(); }; \
  CE int da_##name(int v = __VA_ARGS__) { return v; } \
  struct Ne_##name { int v = da_##name(); };
#define DEFINE(name, value, ...) DEFINE_AS(constexpr, name, __VA_ARGS__)
#define DEFINE_RUN(name, value, ...) DEFINE_AS(inline, name, __VA_ARGS__)
#define CONSTRUCTOR(name, value, ...) constexpr Co_##name::Co_##name() {}
#define CONSTRUCTOR_RUN(name, value, ...) inline Co_##name::Co_##name() {}
#define USE(name, value, ...) \
  { CE Ag_##name v{}; check(#name " aggregate", v.v, value); } \
  { CE Co_##name v; check(#name " constructor", v.v, value); } \
  { CE int v = da_##name(); check(#name " default argument", v, value); } \
  { CE Ne_##name v{}; check(#name " both", v.v, value); }
FORMS(DEFINE)
RUN_FORMS(DEFINE_RUN)
#line 1023
FORMS(CONSTRUCTOR)
#line 1023
RUN_FORMS(CONSTRUCTOR_RUN)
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
#line 1023
  RUN_FORMS(USE)
}
int main() {
  constants();
  report("constants");
  run_time();
  report("run-time values");
}
#endif
