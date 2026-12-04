// [module.unit]/7, [basic.link]/6 (WP-4397): a block-scope `extern` variable
// or function declaration inside a named module interface unit's purview is
// attached to that named module (`@_ZW2m3...`), whereas GMF, `extern "C"`,
// `extern "C++"`, and internal-linkage declarations carry no module prefix.
// Compared with clang's IR (requires clang>=22 for `_ZGIW2m3` attributes;
// clang 19 symbol mangling is covered by `tests/mangle/module_block_extern.cpp`).
//@ expect: ir
//@ std: c++20
//@ requires: clang>=22
module;
inline int gmf_use() {
  extern int gmf_v;
  extern int gmf_f(int);
  return gmf_v + gmf_f(1);
}
extern int gmf_v;
int gmf_f(int x);

export module m3;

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
  extern int fn(int);
  return fn(2);
}
export int fn(int x) { return x + 1; }

export int use_priv_fn() {
  extern int pfn(int);
  return pfn(2);
}
int pfn(int x) { return x + 2; }

namespace ns {
export int use_nw() {
  extern int nw;
  return nw;
}
export int nw = 7;
} // namespace ns

static int sw = 8;
export int use_sw() {
  extern int sw;
  return sw;
}

extern "C" {
int use_ec() {
  extern int ec_w;
  return ec_w;
}
int ec_w = 10;
}

extern "C++" {
int use_ecpp() {
  extern int ecpp_w;
  return ecpp_w;
}
int ecpp_w = 11;
}

export int call_all() { return gmf_use() + use_ec() + use_ecpp(); }
