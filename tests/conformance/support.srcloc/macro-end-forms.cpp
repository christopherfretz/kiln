// [support.srcloc.cons], [cpp.replace.general], [cpp.predefined],
// spec/ast.md §5.8 "Position" (WP-5556): where a source-location builtin inside a
// macro invocation is. The function-like forms give the invocation's `)`;
// without a macro, with an object-like macro and for __LINE__ (the
// preprocessor's own, which already took the end) nothing changed.
//@ expect: compile-ok
//@ std: c++20
#include <source_location>
#define ID(c) c
#define OBJ __builtin_COLUMN()
#define FN() __builtin_COLUMN()
#define NEST(x) ID(x)
#define L0() __LINE__
constexpr int bc = ID(1 * __builtin_COLUMN());
static_assert(bc == 45);
constexpr int bl = ID(
   __builtin_LINE());
static_assert(bl == 17);
constexpr auto sl = ID(std::source_location::current());
static_assert(sl.line() == 19 && sl.column() == 55);
constexpr auto sl2 = ID(
   std::source_location::current());
static_assert(sl2.line() == 22 && sl2.column() == 35);
constexpr int fn_c =        FN();
static_assert(fn_c == 32);
constexpr int nest_c = NEST(     __builtin_COLUMN());
static_assert(nest_c == 52);
// Default arguments and member initializers: the invocation around the use.
constexpr int dl(int l = __builtin_LINE()) { return l; }
constexpr int dc(int c = __builtin_COLUMN()) { return c; }
constexpr std::source_location ds(std::source_location s = std::source_location::current()) { return s; }
constexpr int def_l = ID(
   dl());
static_assert(def_l == 33);
constexpr int def_c = ID(dc());
static_assert(def_c == 30);
constexpr int def_sc = ID(  ds().column());
static_assert(def_sc == 42);
constexpr int def_sl = ID(
   ds().line()
   );
static_assert(def_sl == 41);
struct A { int l = __builtin_LINE(); int c = __builtin_COLUMN(); };
constexpr A agg = ID(
     A{});
static_assert(agg.l == 45 && agg.c == 9);
// These are what they were.
constexpr int direct_c = __builtin_COLUMN();
static_assert(direct_c == 26);
constexpr auto direct = std::source_location::current();
static_assert(direct.column() == 25);
constexpr int obj_c =          OBJ;
static_assert(obj_c == 32);
constexpr int nomac_c = dc();
static_assert(nomac_c == 25);
constexpr int line_arg = ID(
   __LINE__);
static_assert(line_arg == 57);
constexpr int line_body = L0(
   );
static_assert(line_body == 60);
