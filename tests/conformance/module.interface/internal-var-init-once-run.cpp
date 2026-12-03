// [basic.start.dynamic], [basic.link], spec/modules.md §7 (WP-4143):
// an importer and a module implementation unit must not re-emit or re-run
// dynamic initializers of internal-linkage variables (static, anonymous
// namespace, static const, static inline, anonymous-class inline static,
// non-trivial destructor, static thread_local) owned by an imported named
// module interface, while inline variables, inline static data members,
// static locals in inline functions, and inline thread_local variables
// still initialize once via their shared guards.
//@ expect: run
//@ std: c++20
//@ module: ivi=Inputs/internal-var-init.cppm
//@ unit: Inputs/internal-var-init-impl.cpp
//@ stdout: count 13 tls 2 sl 1 1
import ivi;
extern "C" int printf(const char *, ...);

int main() {
  // Expected dynamic initializations of init_count:
  // Interface ordered/internal (7): s_var, anon_var, AnonBox::m, mod_const,
  //   s_const, s_inline, s_tracked
  // Interface exported non-inline (1): exp_var
  // Interface inline / inline static member (2): exp_inline, Box::sm
  // Implementation unit own internals (2): impl_s, impl_anon
  // Static local in exported inline fn (1): sl (first called below/in impl)
  int a = fn_static_local();
  int b = impl_touch();
  int c = fn_static_local();
  int t1 = read_s_tls();
  int t2 = exp_inline_tls;
  int sink = exp_var + exp_inline + Box::sm + t1 + t2 + b;
  (void)sink;
  printf("count %d tls %d sl %d %d\n", get_init_count(), get_tls_count(), a == c, t1 != 0 && t2 != 0);
}
