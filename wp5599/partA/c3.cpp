#include <source_location>
#define ID(c) c
#define L0() __LINE__
#define CALL(f) f(
constexpr int line_arg = ID(
   __LINE__);
constexpr int line_body = L0(
   );
constexpr int dl(int l = __builtin_LINE()) { return l; }
constexpr int dc(int c = __builtin_COLUMN()) { return c; }
constexpr std::source_location ds(std::source_location s = std::source_location::current()) { return s; }
constexpr int def_l = ID(
   dl());
constexpr int def_c = ID(dc());
constexpr int def_sc = ID(  ds().column());
constexpr int def_sl = ID(
   ds().line()
   );
struct A { int l = __builtin_LINE(); int c = __builtin_COLUMN(); };
constexpr A agg = ID(
     A{});
constexpr int nomac_c = dc();
template<int N> struct P;
P<line_arg> *p1; P<line_body> *p2; P<def_l> *p3; P<def_c> *p4; P<def_sc> *p5; P<def_sl> *p6; P<agg.l> *p7; P<agg.c> *p8; P<nomac_c> *p9;
int x = sizeof(*p1) + sizeof(*p2) + sizeof(*p3) + sizeof(*p4) + sizeof(*p5) + sizeof(*p6) + sizeof(*p7) + sizeof(*p8) + sizeof(*p9);
