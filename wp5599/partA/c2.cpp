#include <source_location>
#define ID(c) c
#define TWO(c) c + \
   c
constexpr int bc = ID(1 * __builtin_COLUMN());
constexpr int bl = ID(
   __builtin_LINE());
constexpr auto sl = ID(std::source_location::current());
constexpr auto sl2 = ID(
   std::source_location::current());
constexpr int direct_c = __builtin_COLUMN();
constexpr auto direct = std::source_location::current();
#define OBJ __builtin_COLUMN()
constexpr int obj_c =          OBJ;
#define FN() __builtin_COLUMN()
constexpr int fn_c =        FN();
#define NEST(x) ID(x)
constexpr int nest_c = NEST(     __builtin_COLUMN());
template<int N> struct P;
P<bc> *p1; P<bl> *p2; P<sl.column()> *p3; P<sl.line()> *p4; P<sl2.column()> *p5; P<sl2.line()> *p6; P<direct_c> *p7; P<direct.column()> *p8; P<obj_c> *p9; P<fn_c> *p10; P<nest_c> *p11;
int x = sizeof(*p1) + sizeof(*p2) + sizeof(*p3) + sizeof(*p4) + sizeof(*p5) + sizeof(*p6) + sizeof(*p7) + sizeof(*p8) + sizeof(*p9) + sizeof(*p10) + sizeof(*p11);
