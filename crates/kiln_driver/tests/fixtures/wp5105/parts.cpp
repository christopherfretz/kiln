#include "common.h"

// Give each part its own selection. Reusing a previously computed Q here
// would test only the typedef reader, not settlement of an extent.
constexpr int ordinary(int n = SIZE) { return n; }
template<class T> constexpr int generic(T, int n = SIZE) { return n; }
template<class> struct Default { static constexpr int f(int n = SIZE) { return n; } };
enum Plain { plain = SIZE };
enum class Scoped { scoped = SIZE };
template<class> struct EnumMember { enum { member = SIZE }; };
enum NonFixed { large = SIZE * 0x20000000ULL };
struct Field { int x = SIZE; };
template<class> struct FieldT { int x = SIZE; };
template<class> struct Outer { struct Inner { int x = SIZE; }; };
struct Construct { int x = SIZE; constexpr Construct() {} };
constexpr int variable = SIZE;
constexpr int array[] = { SIZE };
struct Static { static constexpr int n = SIZE; };
template<class> constexpr int variableT = SIZE;
constexpr int body() { return SIZE; }
template<class> constexpr int bodyT() { return SIZE; }
template<class> struct Method { static constexpr int f() { return SIZE; } };
void throwing() noexcept(CHECK);
template<class> constexpr int reached() { return SIZE; }
static_assert(reached<int>() > 0);
constexpr int indirect = reached<int>();
constexpr int indirect_body() { return reached<int>(); }
struct alignas(SIZE) Head { char c; };
struct Array { char buffer[SIZE]; };
constexpr int direct(int n = CHECK ? 4 : 8) { return n; }
struct DirectField { int n = CHECK ? 4 : 8; };
constexpr bool direct_var = CHECK;
template<class> struct Constructor {
  int x;
  constexpr Constructor() : x(SIZE) {}
};
struct alignas(variable) VariableHead { char c; };
template<class> struct StaticT { static constexpr int n = SIZE; };

ROW(P01, 8, 4, ordinary());
ROW(P02, 8, 4, generic(0));
ROW(P03, 8, 4, Default<int>::f());
ROW(P04, 8, 4, plain);
ROW(P05, 8, 4, int(Scoped::scoped));
ROW(P06, 8, 4, EnumMember<int>::member);
ROW(P07, 8, 4, sizeof(NonFixed));
ROW(P08, 8, 4, Field{}.x);
ROW(P09, 8, 4, FieldT<int>{}.x);
ROW(P10, 8, 4, Outer<int>::Inner{}.x);
ROW(P11, 8, 4, Construct{}.x);
ROW(P12, 8, 4, variable);
ROW(P13, 8, 4, array[0]);
ROW(P14, 8, 4, Static::n);
ROW(P15, 8, 4, variableT<int>);
ROW(P16, 8, 4, body());
ROW(P17, 8, 4, bodyT<int>());
ROW(P18, 8, 4, Method<int>::f());
// A noexcept call expression has its own conservative unevaluated charge.
// Read the exception specification from the type to isolate its holder.
static_assert(noexcept(throwing()) == EXPECT(false, true));
ROW(P19, 0, 1, __is_same(decltype(throwing), void() noexcept));
ROW(P20, 8, 4, indirect);
ROW(P21, 8, 4, indirect_body());
ROW(P22, 8, 4, sizeof(Head));
ROW(P23, 8, 4, sizeof(Array));
ROW(P24, 8, 4, direct());
ROW(P25, 8, 4, DirectField{}.n);
ROW(P26, 0, 1, direct_var);
ROW(P27, 8, 4, Constructor<int>{}.x);
ROW(P28, 8, 4, sizeof(VariableHead));
ROW(P29, 8, 4, StaticT<int>::n);
