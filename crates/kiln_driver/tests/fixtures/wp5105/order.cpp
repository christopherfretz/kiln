#include "common.h"

// Declare readers before the types, complete each type, then instantiate.
template<class T> using O01 = Result<sizeof(typename T::Type)>;
template<class T> using O02 = Result<sizeof(T)>;
struct Later { using Type = SELECT; Q member; };
static_assert(O01<Later>::value == (sizeof(NARROW) == sizeof(int) ? 8 : 4));
static_assert(O02<Later>::value == (sizeof(NARROW) == sizeof(int) ? 8 : 4));
struct Forward;
template<class T> using O03 = Result<sizeof(T)>;
struct Forward { Q member; };
static_assert(O03<Forward>::value == (sizeof(NARROW) == sizeof(int) ? 8 : 4));

enum Opaque : Q;
ROW(O04, 8, 4, sizeof(Opaque));
enum Opaque : Q { n };
ROW(O05, 8, 4, sizeof(Opaque));
typedef Q Again;
ROW(O06, 8, 4, sizeof(Again));
typedef Q Again;
ROW(O07, 8, 4, sizeof(Again));
template<class> struct Member { typedef SELECT Type; };
ROW(O08, 8, 4, sizeof(Member<int>::Type));
template struct Member<int>;
ROW(O09, 8, 4, sizeof(Member<int>::Type));

template<class> constexpr int variable = sizeof(Q);
ROW(O10, 8, 4, variable<Test>);
static_assert(variable<long> > 0);
ROW(O11, 8, 4, variable<long>);
template<class> struct Static { static constexpr int member = sizeof(Q); };
ROW(O12, 8, 4, Static<Test>::member);
static_assert(Static<long>::member > 0);
ROW(O13, 8, 4, Static<long>::member);

template<class T, class U = Q> struct TypeDefault { static constexpr int value = sizeof(U); };
ROW(O14, 8, 4, TypeDefault<Test>::value);
template<class T, int N = sizeof(Q)> struct ValueDefault { static constexpr int value = N; };
ROW(O15, 8, 4, ValueDefault<Test>::value);
template<class T> constexpr int body() { return SIZE; }
ROW(O16, 8, 4, body<Test>());
static_assert(body<long>() > 0);
constexpr int warm() { return body<long>(); }
ROW(O17, 8, 4, warm());
template<class> struct Base : IC<Q, 0> {};
ROW(O18, 8, 4, sizeof(Base<Test>::value));
