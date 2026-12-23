// [module.unit]/7, [basic.link]/6 (WP-4397): a block-scope `extern` variable
// or function declaration inside a named module's purview is attached to that
// module and carries its `<module-name>` prefix (`W2m3`), whether the later
// namespace-scope declaration is exported or not, and including `extern
// thread_local` (`_ZW2m3...`, `_ZTWW2m3...`, `_ZTHW2m3...`). Declarations in
// the global module fragment, `extern "C"`, `extern "C++"`, or with internal
// linkage carry no module prefix.
module;
inline int gmf_use() {
  extern int gmf_v;
  extern int gmf_f(int);
  return gmf_v + gmf_f(1);
}
int gmf_v = 5;
int gmf_f(int x) { return x + 1; }

export module m3;

export int use_exp_var() {
  extern int w;
  return w;
}
export int w = 3;

export int use_mod_var() {
  extern int mw;
  return mw;
}
int mw = 4;

export int use_ext_only() {
  extern int ext_w;
  return ext_w;
}

export int use_exp_fn() {
  extern int fn(int);
  return fn(2);
}
export int fn(int x) { return x * 2; }

export int use_mod_fn() {
  extern int mfn(int);
  return mfn(2);
}
int mfn(int x) { return x + 3; }

namespace ns {
export int use_ns_var() {
  extern int nw;
  return nw;
}
export int nw = 7;

export int use_ns_fn() {
  extern int nf(int);
  return nf(3);
}
export int nf(int x) { return x + 4; }
} // namespace ns

int dyn_init();
export int use_tls() {
  extern thread_local int tw;
  return tw;
}
export thread_local int tw = dyn_init();

static int sw = 8;
export int use_static() {
  extern int sw;
  return sw;
}

namespace {
int use_anon() {
  extern int aw;
  return aw;
}
int aw = 9;
} // namespace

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

export int drive() {
  return gmf_use() + use_anon() + use_ec() + use_ecpp();
}
