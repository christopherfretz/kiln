struct A {
  void f() {}
}
#pragma clang fp contract(fast)
;
double g(double a, double b, double c) { return a * b + c; }
