#ifndef KILN_TEST_EXTERN_TEMPLATE_CONSTEXPR_TLS_H
#define KILN_TEST_EXTERN_TEMPLATE_CONSTEXPR_TLS_H

extern int dyn_calls;
extern int dtor_calls;
int next_val();

struct TlsDtor {
  int x;
  TlsDtor(int v) : x(v) {}
  ~TlsDtor() { dtor_calls += x; }
};

template <class T> struct A {
  static constexpr int v = 17;
  static inline thread_local int t_const = 5;
  static inline thread_local int t_dyn = next_val();
  static inline thread_local TlsDtor t_dtor = TlsDtor(100);
};

template <class T> constexpr int vce = 31;
template <class T> thread_local int vt_dyn = next_val() + 100;

struct DefAddrs {
  const int *v;
  int *t_const;
  int *t_dyn;
  const int *vce;
  int *vt_dyn;
};

DefAddrs def_addrs();

#endif
