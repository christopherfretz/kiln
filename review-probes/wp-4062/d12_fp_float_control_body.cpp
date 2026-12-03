struct A {
  double f(double a, double b) {
#pragma float_control(precise, off, push)
    return a + b;
  }
  double g(double a, double b) { return a + b; }
};
#pragma float_control(pop)
double h(double a, double b) { return a * b + a; }
