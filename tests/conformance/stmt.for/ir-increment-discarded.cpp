// [stmt.for]/1, [expr.context]/2: the increment of a `for` is a
// discarded-value expression, also in an instantiated function template:
// a volatile glvalue in it is read (`load volatile`, compared with clang's
// IR), and a constant it only names is not odr-used ([basic.def.odr]/5),
// whatever the body is, so `[=]` does not capture it (WP-6206). clang 19
// and 22 capture such a constant, a recorded deviation: the closure's size
// differs.
//@ expect: ir
//@ args: -Wno-unused-value
template <class T> int reads(T *p, int n) {
  int r = 0;
  for (; r < n; *p) ++r;
  return r;
}
template int reads<volatile int>(volatile int *, int);
template int reads<int>(int *, int);

int reads_plain(volatile int *p, int n) {
  int r = 0;
  for (; r < n; *p) ++r;
  return r;
}

struct Pair { int a, b; };

// The size of a closure that captures an object of `type` in clang. A macro, so
// that both compilers see the same assertion.
#ifdef __KILN__
#define CLOSURE_SIZE(type) 1
#else
#define CLOSURE_SIZE(type) sizeof(type)
#endif

// Never called, so it has no IR: the closures differ from clang's.
inline void sizes() {
  constexpr int k = 5;
  constexpr Pair c{1, 2};
  auto scalar = [=] { int r = 0; for (int i = 0; i < 6; ++i, k) ++r; return r; };
  auto object = [=] { int r = 0; for (int i = 0; i < 6; ++i, c) ++r; return r; };
  static_assert(sizeof scalar == CLOSURE_SIZE(int) && sizeof object == CLOSURE_SIZE(Pair));
}
