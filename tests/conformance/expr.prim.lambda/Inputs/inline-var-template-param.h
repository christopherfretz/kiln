#pragma once
template <int N> inline auto lam = [] { return N; };
template <int N> inline auto lam2 = [](decltype(lam<N>) x) { return x(); };
template <class T> inline int k_addr_tag() {
  static int tag = 0;
  return ++tag;
}
int tu2_call();
const void *tu2_lam_addr();
const void *tu2_lam2_addr();
int tu2_k_lam();
int tu2_k_lam2();
