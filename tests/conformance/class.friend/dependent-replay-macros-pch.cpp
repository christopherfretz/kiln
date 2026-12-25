// The constraints of dependent-replay-macros.cpp read from a precompiled
// header: the place of a selected constructor is restored with its macros.
//@ expect: compile-ok
//@ std: c++20
//@ pch: Inputs/dependent-replay-macros.h

#define IS(A, N, T) static_assert(sizeof(R<A>::N(1)) == sizeof(T))
#define SAME(A, T) \
  IS(A, p1, T); IS(A, p2, int); \
  IS(A, q1, int); IS(A, q2, T); IS(A, q3, int); \
  IS(A, t1, T); IS(A, t2, int); IS(A, t3, char); \
  IS(A, u1, int); IS(A, u2, int); IS(A, u3, char); \
  IS(A, a1, T); IS(A, a2, int); \
  IS(A, b1, T); IS(A, b2, int); \
  IS(A, o1, T); IS(A, o2, int); IS(A, o3, int); \
  IS(A, s1, T); IS(A, s2, int); \
  IS(A, k1, int); IS(A, k2, T); \
  IS(A, m1, T); IS(A, m2, int); \
  IS(A, i1, T); IS(A, i2, int)
SAME(int, int);
SAME(long, char);
