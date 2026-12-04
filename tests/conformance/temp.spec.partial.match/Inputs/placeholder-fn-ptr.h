// Minimal header for placeholder NTTP partial-specialization tests (WP-4224).
#pragma once

struct Tag {};
inline int fn_i_i(int) { return 0; }
inline int fn_i_i_ne(int) noexcept { return 0; }
inline double fn_d_i(int) { return 0.0; }
inline int fn_i_d(double) { return 0; }
inline int fn_var(int, ...) { return 0; }
inline int fn_vp(void *) { return 0; }
using FnID = int (*)(double);
inline FnID fn_ret_fp(int) { return nullptr; }
inline const Tag fn_cs_i(int) { return {}; }
inline Tag fn_s_i(int) { return {}; }

inline int g_int = 0;
inline const int g_cint = 0;
inline int *g_pint = &g_int;
inline const int *g_cpint = &g_int;
inline int g_arr3[3] = {};
inline const int g_carr3[3] = {};
inline int g_arr4[4] = {};

inline int &fn_ri_i(int) { return g_int; }
inline const int &fn_cri_i(int) { return g_cint; }
inline int *fn_pi_i(int) { return &g_int; }

struct C {
  int f(int);
  int fc(int) const;
  int fr(int) &;
  int frr(int) &&;
  int g(double);
  int m;
  const int cm;
  int *p;
  const int *cp;
};

struct B { int f(int); };
struct D : B { int g(int); };
