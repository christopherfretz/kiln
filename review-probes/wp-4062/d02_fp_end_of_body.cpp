struct A {
  double f(double a, double b, double c) {
    double r = a * b + c;
#pragma clang fp contract(fast)
  }
};
