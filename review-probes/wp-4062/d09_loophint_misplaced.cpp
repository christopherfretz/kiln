struct A {
  int f(int n) {
    int s = 0;
#pragma clang loop unroll(enable)
    s = n;
    return s;
  }
  void g() {
#pragma clang loop unroll(enable)
  }
};
