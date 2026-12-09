// [stmt.ranged] (WP-4833): PGO counter generation for a range-based `for`
// statement whose range-initializer contains a conditional expression (`?:`).
//@ args: -fprofile-instr-generate -Xclang -disable-llvm-passes
struct Vec {
  int data[2];
  int *begin() { return data; }
  int *end() { return data + 2; }
};
Vec v1{{1, 2}}, v2{{3, 4}};

int g(bool c) {
  int s = 0;
  for (int x : c ? v1 : v2) {
    s += x;
  }
  return s;
}
