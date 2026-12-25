// A class template whose constraints come from macros: R<int> is a friend of
// the class C with the private constructor, R<long> is not.
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
#define PRIV (sizeof(C(1)) > 0)
#define OPEN (sizeof(Z) > 0)
#define NONE (sizeof(Z) > 100)
#define REQ(...) requires (__VA_ARGS__)
#define ID(...) __VA_ARGS__
#define DECL(N, ...) \
  static int N(int) requires (__VA_ARGS__); \
  static char N(...);
// Two functions from one macro, one argument in two places.
#define PAIR(N, M) DECL(N, PRIV) DECL(M, OPEN)
#define TWICE(N, X) \
  static int N##1(int) requires (X); \
  static char N##1(...); \
  static int N##2(int) requires ((X) || OPEN); \
  static char N##2(...); \
  static int N##3(int) requires ((X) && NONE); \
  static char N##3(...);
// A constraint of an inner macro before and after one of the outer macro.
#define INNER_FIRST(N, M) DECL(N, PRIV) static int M(int) requires OPEN; static char M(...);
#define INNER_LAST(N, M) static int N(int) requires PRIV; static char N(...); DECL(M, OPEN)
#define OPT(N, X, ...) \
  static int N(int) requires (X __VA_OPT__(|| (__VA_ARGS__))); \
  static char N(...);
#define PASTE(A, B) A##B
#define STATIC static

template <class Z> struct R {
  PAIR(p1, p2)
  DECL(q1, OPEN) DECL(q2, PRIV) DECL(q3, OPEN)
  TWICE(t, PRIV)
  TWICE(u, OPEN)
  INNER_FIRST(a1, a2)
  INNER_LAST(b1, b2)
  OPT(o1, PRIV)
  OPT(o2, PRIV, OPEN)
  OPT(o3, OPEN, PRIV)
  static int s1(int) requires (sizeof(PASTE(, C)(1)) > 0); static char s1(...);
  static int s2(int) requires (sizeof(PASTE(Z, )) > 0); static char s2(...);
  static int k1(int) REQ(PRIV || OPEN); static char k1(...);
  static int k2(int) REQ(ID(ID(OPEN) && ID(PRIV))); static char k2(...);
  ID(static int m1(int) requires (sizeof(C(1)) > 0); static char m1(...);
     static int m2(int) requires (sizeof(Z) > 0); static char m2(...);)
#define NAME i1
#define CONDITION PRIV
#include "dependent-replay-members.inc"
#define NAME i2
#define CONDITION OPEN
#include "dependent-replay-members.inc"
  STATIC decltype(C(1), 1) d1();
  STATIC ID(decltype(C(1), 1)) d2();
};
