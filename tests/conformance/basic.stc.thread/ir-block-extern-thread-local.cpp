// [basic.stc.thread]/1, [basic.link]/6 (WP-4396): IR for block-scope
// `extern thread_local` (constant-initialized before use, dynamically
// initialized, external-only, reference, internal `static thread_local`,
// and GNU `tls_model` attributes) alongside genuine block-scope
// `static thread_local` and `thread_local`. Compared with clang's IR.
//@ expect: ir
//@ std: c++20
int init();

thread_local int t_before = 4;
int use_before() {
  extern thread_local int t_before;
  return t_before;
}

int use_dyn() {
  extern thread_local int t_dyn;
  return t_dyn;
}
thread_local int t_dyn = init();

int use_ext() {
  extern thread_local int t_ext;
  return t_ext;
}

int use_ref() {
  extern thread_local int &r_ext;
  return r_ext;
}

static thread_local int t_st = 4;
int use_st() {
  extern thread_local int t_st;
  return t_st;
}

static thread_local int t_st_dyn = init();
int use_st_dyn() {
  extern thread_local int t_st_dyn;
  return t_st_dyn;
}

[[gnu::tls_model("initial-exec")]] thread_local int t_ie = 8;
int use_ie() {
  extern thread_local int t_ie;
  return t_ie;
}

[[gnu::tls_model("local-exec")]] thread_local int t_le = 9;
int use_le() {
  extern thread_local int t_le;
  return t_le;
}

int local_tls() {
  static thread_local int loc_s = 1;
  thread_local int loc_t = 2;
  return loc_s + loc_t;
}
