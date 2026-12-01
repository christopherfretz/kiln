// Function-name spans (spec/ast.md §24.6, WP-3883): dump labels and sort keys
// print floating-point template arguments losslessly (`exact_floats`) so
// distinct specializations never collide or fall back to insertion order,
// while the `fn-name '...'` (`__PRETTY_FUNCTION__`) bytes stay in clang form.
//@ fn-names: nttp-float-exact.names
//@ std: c++20
struct F { double d; };
union U { struct { int x; }; int y; };
template <auto V> const char *ei() { return __PRETTY_FUNCTION__; }
template <const F *P> const char *pf() { return __PRETTY_FUNCTION__; }
template <F V> void wrap() { (void)pf<&V>(); }
// Instantiated in reverse key order (`1e0` before `1.0000000000000002e0`) to
// pin deterministic key-based sorting when `bytes` collide.
template const char *ei<1.0>();
template const char *ei<1.0000000000000002>();
template const char *ei<1.0f>();
template const char *ei<__builtin_inf()>();
template const char *ei<__builtin_nan("")>();
template const char *ei<U{.x = 1}>();
template void wrap<F{0.25}>();
