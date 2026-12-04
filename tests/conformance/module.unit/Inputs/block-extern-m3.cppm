module;
inline int gmf_use() {
  extern int gmf_v;
  extern int gmf_f(int);
  return gmf_v + gmf_f(1);
}
int gmf_v = 5;
int gmf_f(int x) { return x + 1; }

export module be_m;
export import :part;
import :impl;

export int use3() {
  extern int w;
  return w;
}
export int w = 3;

export int use_priv() {
  extern int priv_w;
  return priv_w;
}
int priv_w = 4;

export int use_fn() {
  extern int fn();
  return fn();
}
export int fn() { return 6; }

export int use_priv_fn() {
  extern int pfn();
  return pfn();
}
int pfn() { return 7; }

namespace ns {
export int use_nw() {
  extern int nw;
  return nw;
}
export int nw = 8;
} // namespace ns

extern "C" {
int use_ec() {
  extern int ec_w;
  return ec_w;
}
int ec_w = 9;
}

extern "C++" {
int use_ecpp() {
  extern int ecpp_w;
  return ecpp_w;
}
int ecpp_w = 10;
}

export int check_internal_and_gmf() {
  return gmf_use() + use_ec() + use_ecpp() + use_impl_var() + use_impl_fn();
}
