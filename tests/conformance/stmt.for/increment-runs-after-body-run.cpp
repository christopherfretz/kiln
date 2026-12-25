// [stmt.for]/1: the increment of a `for` is analyzed before the body and
// runs after it, also after a `continue`: with temporaries, a lambda and
// an immediate invocation in it, and in a constant expression (WP-6206).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: b0 +c -b1 +c -2 | b0 l1 b1 l2 b2 l3 3 | 2410
extern "C" int printf(const char *, ...);

consteval int one() { return 1; }
consteval int ten(int x) { return 10 * x; }

struct Temporary {
  int value;
  Temporary(int x) : value(x) { printf("+"); }
  ~Temporary() { printf("-"); }
};
int comma() { printf("c "); return 0; }

int temporary() {
  int r = 0;
  for (int i = 0; i < 2; i += Temporary(one()).value, comma()) {
    printf("b%d ", i);
    ++r;
    if (i == 0) continue;
    r += 0;
  }
  return r;
}

int lambda(int n) {
  int r = 0;
  for (int i = 0; i < n; i += [&, step = one()] { printf("l%d ", i + step); return step; }()) {
    printf("b%d ", i);
    ++r;
  }
  return r;
}

// The digits record the order: the body adds `i`, the increment shifts.
constexpr int order(int n) {
  int r = 0;
  for (int i = 1; i <= n; i += one(), r *= ten(1)) {
    if (i == 3) { r += 11; continue; }
    r += i + 1;
  }
  return r;
}
static_assert(order(1) == 20);
static_assert(order(3) == 2410);

int main() {
  printf("%d | ", temporary());
  printf("%d | ", lambda(3));
  int three = 3;
  printf("%d\n", order(three));
}
