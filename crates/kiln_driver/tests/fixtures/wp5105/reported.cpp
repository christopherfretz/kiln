// Original WP-5078 r2 F5 and r3 F7 families. The conversion of S to D6*
// selects a different X constructor when the noexcept test changes.
#include "common.h"
struct Meta {};
struct Other {};
template<class T> struct TrB {
  using type = typename Pick<noexcept(Guard<T>()), Meta, Other>::type;
};
struct D6 : TrB<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct X {
  int v;
  constexpr X(Meta *) : v(1) {}
  constexpr X(Other *) : v(2) {}
};
template<int> struct IntOf { using type = int; };
template<> struct IntOf<2> { using type = long long; };

typedef char Aligned __attribute__((aligned(X(S{}).v * 8)));
struct H39 { char c; Aligned field; };
typedef int Vector __attribute__((vector_size(X(S{}).v * 8)));
struct H49 { Vector field; };
using Q14 = IntOf<X(S{}).v>::type;
struct alignas(Q14) H33 { char c; };

enum Q12 : IntOf<X(S{}).v>::type { q12 };
enum Q13 : Pick<noexcept(Guard<long>()), int, long long>::type { q13 };
enum Copy : __underlying_type(Q12) { c };
enum Promoted : decltype(+q13) { p };
struct WithUnderlying { __underlying_type(Q12) member; };
struct ArrayControl { char a[SIZE]; };
struct alignas(SIZE) HeadControl { char c; };

ROW(A39, 32, 16, sizeof(H39));
ROW(A49, 16, 8, sizeof(H49));
ROW(A14, 8, 4, sizeof(Q14));
ROW(A33, 8, 4, sizeof(H33));
ROW(A40, 8, 4, sizeof(__underlying_type(Q12)));
ROW(A41, 8, 4, sizeof(+q12));
ROW(A42, 8, 4, sizeof(q12 + 0));
ROW(A43, 8, 4, sizeof(Copy));
ROW(A44, 8, 4, sizeof(Promoted));
ROW(A45, 8, 4, sizeof(WithUnderlying));
ROW(A46, 0, 1, __is_same(__underlying_type(Q12), int));
ROW(A12, 8, 4, sizeof(Q12));
ROW(A13, 8, 4, sizeof(Q13));
ROW(A15, 8, 4, sizeof(ArrayControl));
ROW(A16, 8, 4, sizeof(HeadControl));
