// [temp.explicit]/12,14 (WP-4180): two-TU link and runtime test pairing an
// `extern template` declaration TU with an explicit instantiation definition
// TU (`template struct A<int>;`). Verifies address identity of `static
// constexpr` (`available_externally` vs `weak_odr`), per-thread isolation of
// constant-initialized `static inline thread_local`, per-thread dynamic
// initialization via `_ZTW` -> `extern_weak _ZTH`, and thread-exit destruction.
//@ expect: run
//@ std: c++20
//@ args: -pthread
//@ unit: Inputs/extern-template-constexpr-tls-tu2.cpp
//@ stdout: 1 1 1 1 1
//@ stdout: 17 31 5 10 111 100
//@ stdout: 5 4 100

#include "Inputs/extern_template_constexpr_tls.h"

extern "C" int printf(const char *, ...);
extern "C" int pthread_create(unsigned long *, const void *, void *(*)(void *), void *);
extern "C" int pthread_join(unsigned long, void **);

extern template struct A<int>;
extern template constexpr int vce<int>;
extern template thread_local int vt_dyn<int>;

static void *worker(void *) {
  if (*&A<int>::v != 17 || *&vce<int> != 31)
    return (void *)1;
  if (A<int>::t_const != 5)
    return (void *)2;
  A<int>::t_const = 99;
  int d = A<int>::t_dyn;
  int vd = vt_dyn<int>;
  if (d != 12 || vd != 113)
    return (void *)3;
  if (A<int>::t_dtor.x != 100)
    return (void *)4;
  return nullptr;
}

int main() {
  DefAddrs da = def_addrs();
  printf("%d %d %d %d %d\n", da.v == &A<int>::v, da.t_const == &A<int>::t_const,
         da.t_dyn == &A<int>::t_dyn, da.vce == &vce<int>, da.vt_dyn == &vt_dyn<int>);
  printf("%d %d %d %d %d %d\n", *&A<int>::v, *&vce<int>, A<int>::t_const, A<int>::t_dyn,
         vt_dyn<int>, A<int>::t_dtor.x);
  unsigned long th;
  void *res = nullptr;
  pthread_create(&th, nullptr, worker, nullptr);
  pthread_join(th, &res);
  if (res != nullptr)
    return 10 + (int)(long)res;
  printf("%d %d %d\n", A<int>::t_const, dyn_calls, dtor_calls);
  return 0;
}
