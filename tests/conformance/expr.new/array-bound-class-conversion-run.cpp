// [dcl.array]/1, [expr.new]/8: array declarator and array new-expression with
// class-type bounds (compile-time constexpr and runtime conversion functions).
//@ std: c++20
//@ expect: run
//@ stdout: 2 10 1 15 1 21
extern "C" int printf(const char *, ...);

struct CI {
  constexpr operator int() const { return 2; }
};

static int calls = 0;
struct RunCI {
  int n;
  operator int() const {
    ++calls;
    return n;
  }
};

int ca[CI{}];

int main() {
  int *p1 = new int[CI{}];
  p1[0] = 4;
  p1[1] = 6;
  int sum1 = p1[0] + p1[1];
  delete[] p1;

  calls = 0;
  int *p2 = new int[RunCI{5}];
  int c2 = calls;
  int sum2 = 0;
  for (int i = 0; i < 5; ++i) {
    p2[i] = i + 1;
    sum2 += p2[i];
  }
  delete[] p2;

  calls = 0;
  int (*p3)[2] = new int[RunCI{3}][CI{}];
  int c3 = calls;
  int sum3 = 0;
  for (int i = 0; i < 3; ++i) {
    for (int j = 0; j < 2; ++j) {
      p3[i][j] = i * 2 + j + 1;
      sum3 += p3[i][j];
    }
  }
  delete[] p3;

  printf("%zu %d %d %d %d %d\n", sizeof(ca) / sizeof(int), sum1, c2, sum2, c3, sum3);
  return 0;
}
