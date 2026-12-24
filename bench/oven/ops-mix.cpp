//@ args: -fconstexpr-steps=100000000
// The evaluator operations the other header-free entries hardly run
// (docs/VALIDATION.md "Constant-evaluation guard"): floating point, pointer
// difference and comparison, exceptions, bit casts, member pointers, 128-bit
// integers, unions and whole-object copies.

struct Bad {
  int v;
};

constexpr int thrower(int i) {
  if (i % 3 == 0) throw Bad{i};
  return i;
}

constexpr int exceptions(int n) {
  int s = 0;
  for (int i = 0; i < n; ++i) {
    try {
      s += thrower(i) & 7;
    } catch (const Bad &b) {
      s += b.v & 3;
    }
  }
  return s;
}

constexpr double floats(int n) {
  double s = 0, x = 0.5;
  float f = 1;
  for (int i = 1; i < n; ++i) {
    x = x * 1.0000001 + 1.0 / i;
    f = f * 0.999f + float(i);
    s += x - f;
    if (s > 1e6) s *= 0.5;
    s += int(x) & 1;
  }
  return s;
}

constexpr long pointers(int n) {
  int a[64] = {};
  long s = 0;
  for (int i = 0; i < n; ++i) {
    int *p = a + i % 64, *q = a + i * 7 % 64;
    s += p - q;
    if (p < q) ++s;
    if (p != q) --s;
  }
  return s;
}

struct A {
  int x[4];
};
struct B {
  short y[8];
};

constexpr int casts(int n) {
  int s = 0;
  for (int i = 0; i < n; ++i) {
    A a{{i, i + 1, i + 2, i + 3}};
    B b = __builtin_bit_cast(B, a);
    s += b.y[i % 8];
  }
  return s;
}

struct M {
  int a = 1, b = 2;
  constexpr int f(int i) const { return a + i; }
  constexpr int g(int i) const { return b - i; }
};

constexpr int members(int n) {
  M m;
  int M::*d[] = {&M::a, &M::b};
  int (M::*c[])(int) const = {&M::f, &M::g};
  int s = 0;
  for (int i = 0; i < n; ++i) s += m.*d[i % 2] + (m.*c[i % 2])(i & 3);
  return s;
}

constexpr unsigned long long wide(int n) {
  unsigned __int128 a = 1, b = 0x9e3779b97f4a7c15;
  for (int i = 0; i < n; ++i) a = a * b + (a >> 61) + i % 5;
  return (unsigned long long)(a >> 64);
}

struct Slot {
  union {
    A small;
    long big;
  };
  bool is_big;
};

constexpr long unions(int n) {
  Slot t[8] = {};
  long s = 0;
  for (int i = 0; i < n; ++i) {
    Slot &e = t[i % 8];
    if (i % 3) {
      e.small = A{{i, 1, 2, 3}};
      e.is_big = false;
    } else {
      e.big = i;
      e.is_big = true;
    }
    Slot c = t[i * 5 % 8];
    s += c.is_big ? c.big : c.small.x[i % 4];
  }
  return s;
}

static_assert(exceptions(10000) == 28332);
static_assert(floats(20000) != 0);
static_assert(pointers(20000) != 1);
static_assert(casts(10000) != 1);
static_assert(members(20000) != 1);
static_assert(wide(20000) != 0);
static_assert(unions(10000) != 1);

int main() {}
