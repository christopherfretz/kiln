// [expr.const]/16, [stmt.for]/1, [intro.execution]/5: the increment of a
// `for` is a full-expression of its own, so an immediate invocation in it
// is evaluated at compile time whatever the body is. kiln completed the
// increment after the body, whose first full-expression had by then
// dropped the invocation: it became a run-time call of a function without
// a definition (WP-6206).
//@ expect: run
//@ strict-diags
//@ stdout: 1 1 2 2 | 3 3 3 3 | 3 2 9 | 6 6 3 | 5 5 | 3 3 3 | 4 4 | 2
extern "C" int printf(const char *, ...);

consteval int one() { return 1; }
consteval int two() { return 2; }
int id(int x) { return x; }
int by_default(int x = one()) { return x; }
struct Member { int v = one(); };

// The body: an expression, a compound statement, a declaration, none.
int expression(int n) { int r = 0; for (int i = 0; i < n; i += one()) ++r; return r; }
int compound(int n) { int r = 0; for (int i = 0; i < n; i += one()) { ++r; } return r; }
int declaration(int n) { int r = 1; for (int i = 0; i < n; i += one()) { int q = 1; r += q; } return r; }
int none(int n) { int i = 0; for (; i < n; i += two()) {} return i; }

// A function template, a member of a class template, a lambda, a generic
// lambda.
template <class T> int in_template(T n) { T r = 0; for (T i = 0; i < n; i += one()) ++r; return r; }
template <class T> struct Class {
  int f(int n) { int r = 0; for (T i = 0; i < n; ++i, id(one())) ++r; return r; }
};

// The body holds invocations of its own: each is evaluated in its own
// full-expression.
int own(int n) { int r = 0; for (int i = 0; i < n; i += one()) r += one(); return r; }
int nested(int n) {
  int r = 0;
  for (int i = 0; i < n; i += two())
    for (int j = 0; j < one(); j += one()) ++r;
  return r;
}
int own_default(int n) {
  int r = 0;
  for (int i = 0; i < n; i += by_default()) { r += by_default(two()); r += by_default(); }
  return r;
}

// Through a default argument, a default member initializer, a lambda's
// init-capture.
int default_arg(int n) { int r = 0; for (int i = 0; i < n; i += by_default()) r += 2; return r; }
int member_init(int n) { int r = 0; for (int i = 0; i < n; i += Member{}.v) r += 2; return r; }
int init_capture(int n) {
  int r = 0;
  for (int i = 0; i < n; i += [x = one()] { return x; }()) ++r;
  return r;
}

// `continue` and `break` in the body.
int with_continue(int n) { int r = 0; for (int i = 0; i < n; i += one()) { ++r; continue; } return r; }
int with_break(int n) { int r = 0; for (int i = 0;; i += one()) { if (i == n) break; ++r; } return r; }

// An immediate-escalating function that stays a run-time function: its
// invocation is a constant expression.
template <class T> constexpr int escalating(T n) {
  int r = 0;
  for (T i = 0; i < n; i += one()) ++r;
  return r;
}
constexpr int at_compile_time = escalating(3);

int main() {
  auto lambda = [](int n) { int r = 0; for (int i = 0; i < n; i += one()) ++r; return r; };
  auto generic = [](auto n) { int r = 0; for (decltype(n) i = 0; i < n; i += one()) ++r; return r; };
  int run = 3;
  printf("%d %d %d %d | ", expression(1), compound(1), declaration(1), none(1));
  printf("%d %d %d %d | ", in_template(run), Class<int>{}.f(run), lambda(run), generic(run));
  printf("%d %d %d | ", own(run), nested(run), own_default(run));
  printf("%d %d %d | ", default_arg(run), member_init(run), init_capture(run));
  printf("%d %d | ", with_continue(5), with_break(5));
  printf("%d %d %d | ", escalating(run), at_compile_time, escalating(3L));
  // The other operand of a comma, on either side.
  int a = 0, b = 0;
  for (int i = 0; i < 4; ++i, id(one())) ++a;
  for (int i = 0; i < 4; id(one()), ++i) ++b;
  printf("%d %d | ", a, b);
  int c = 0;
  for (int i = 0; i < 4; i += one() + one()) ++c;
  printf("%d\n", c);
}
