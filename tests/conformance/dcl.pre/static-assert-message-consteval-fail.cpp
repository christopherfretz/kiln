// [dcl.pre]/12 (P2741R3): when a static_assert-declaration fails, its
// user-generated message is evaluated as a constant expression and diagnosed
// as "the message in a static assertion must be produced by a constant
// expression" (not as an immediate invocation outside a constant-evaluated
// context), including for consteval calls via `f()`, `(&f)()`, and `(*&f)()`
// in both non-template and template instantiations (WP-4927; spec/sema.md §4.6).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ diag: 34:22 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 34:15 error "static assertion failed"
//@ diag: 35:22 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 35:15 error "static assertion failed"
//@ diag: 36:22 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 36:15 error "static assertion failed"
//@ diag: 38:24 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 44:15 note "in instantiation of function template specialization 'f<0>' requested here"
//@ diag: 38:17 error "static assertion failed due to requirement '0 > 0'"
//@ diag: 39:24 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 39:17 error "static assertion failed due to requirement '0 > 0'"
//@ diag: 40:24 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 40:17 error "static assertion failed due to requirement '0 > 0'"
//@ diag: 41:24 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 41:17 error "static assertion failed due to requirement '0 > 0'"
//@ diag: 42:24 error "the message in a static assertion must be produced by a constant expression"
//@ diag: 42:17 error "static assertion failed due to requirement '0 > 0'"
struct View {
  const char* p;
  unsigned long n;
  constexpr const char* data() const { return p; }
  constexpr unsigned long size() const { return n; }
};
consteval View bad_msg() { const int* p = nullptr; return View{"x", static_cast<unsigned long>(*p)}; }
template <int N> consteval View dep_bad_msg() { const int* p = nullptr; return View{"x", static_cast<unsigned long>(*p + N)}; }
static_assert(false, bad_msg());
static_assert(false, (&bad_msg)());
static_assert(false, (*&bad_msg)());
template <int N> void f() {
  static_assert(N > 0, bad_msg());
  static_assert(N > 0, (&bad_msg)());
  static_assert(N > 0, (*&bad_msg)());
  static_assert(N > 0, dep_bad_msg<N>());
  static_assert(N > 0, (&dep_bad_msg<N>)());
}
template void f<0>();
