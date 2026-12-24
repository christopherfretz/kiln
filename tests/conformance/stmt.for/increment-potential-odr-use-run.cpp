// [basic.def.odr]/5, [stmt.for]/1: the increment of a `for` is a
// full-expression of its own, completed before the body. A constant whose
// value it reads is not odr-used, so a lambda does not capture it and a
// static data member needs no definition, whatever the body is (WP-6206).
//@ expect: run
//@ strict-diags
//@ stdout: 2 2 1 1 | 2
extern "C" int printf(const char *, ...);

struct Step { static const int value = 5; };

int static_member() {
  int r = 0;
  for (int i = 0; i < 6; i += Step::value) ++r;
  return r;
}

int main() {
  const int k = 5;
  auto expression = [=] { int r = 0; for (int i = 0; i < 6; i += k) ++r; return r; };
  auto compound = [=] { int r = 0; for (int i = 0; i < 6; i += k) { ++r; } return r; };
  // Nothing is captured: both closures are empty classes.
  printf("%d %d %d %d | ", expression(), compound(), (int)sizeof expression, (int)sizeof compound);
  printf("%d\n", static_member());
}
