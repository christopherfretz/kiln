#pragma once
// The functions that use the variables of var-template-constant-again.h, which an
// importer of the module has already.
#ifndef IMPORTED
#include "var-template-constant-again.h"
#endif

// In every order of the uses, and without that of `a`.
#define USES(N)                                                                \
  namespace uqp##N {                                                           \
  constexpr int I = 1;                                                         \
  inline int u() { return a##N<I>; }                                           \
  inline int q() { return c##N<I>; }                                           \
  inline int p() { return b##N<I>; }                                           \
  }                                                                            \
  namespace upq##N {                                                           \
  constexpr int I = 2;                                                         \
  inline int u() { return a##N<I>; }                                           \
  inline int p() { return b##N<I>; }                                           \
  inline int q() { return c##N<I>; }                                           \
  }                                                                            \
  namespace puq##N {                                                           \
  constexpr int I = 3;                                                         \
  inline int p() { return b##N<I>; }                                           \
  inline int u() { return a##N<I>; }                                           \
  inline int q() { return c##N<I>; }                                           \
  }                                                                            \
  namespace pq##N {                                                            \
  constexpr int I = 4;                                                         \
  inline int p() { return b##N<I>; }                                           \
  inline int q() { return c##N<I>; }                                           \
  }

USES(1)
USES(2)
USES(3)
USES(4)
USES(5)
USES(6)

inline int long_u() { return a7<1>; }
inline int long_q() { return d7<1>; }
inline int long_p() { return b7<1>; }
inline int in_template_u() { return a7<2>; }
inline int in_template_p() { return b7<2>; }
inline int in_template_r() { return f7<2>(); }
