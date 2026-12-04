// Named-module interface for ../internal-var-init-once-run.cpp (WP-4143):
// exercises internal-linkage dynamic initializers (static, anonymous
// namespace, static const, static inline, anonymous-class inline static,
// non-trivial destructor, static thread_local) alongside module-linkage
// const, exported non-inline, exported inline, inline static data member,
// static local in an exported inline function, and exported inline
// thread_local.
export module ivi;

int init_count = 0;
int bump() { return ++init_count; }

static int s_var = bump();
namespace {
int anon_var = bump();
struct AnonBox {
  inline static int m = bump();
};
} // namespace
const int mod_const = bump();
static const int s_const = bump();
static inline int s_inline = bump();

struct Tracked {
  int v;
  Tracked() : v(bump()) {}
  ~Tracked() { init_count += 100; }
};
static Tracked s_tracked;

export int exp_var = bump();
export inline int exp_inline = bump();
export struct Box {
  inline static int sm = bump();
};

export inline int fn_static_local() {
  static int sl = bump();
  return sl;
}

int tls_count = 0;
int tls_bump() { return ++tls_count; }
static thread_local int s_tls = tls_bump();
export inline thread_local int exp_inline_tls = tls_bump();

int read_s_tls_inner() { return s_tls; }

export int get_init_count() { return init_count; }
export int get_tls_count() { return tls_count; }
export int read_s_tls() { return read_s_tls_inner(); }
export int impl_touch();
