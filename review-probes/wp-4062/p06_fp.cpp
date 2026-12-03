struct F {
  double a(double x, double y, double z) {
#pragma clang fp contract(fast)
    return x * y + z;
  }
  double b(double x, double y, double z) { return x * y + z; }
  double c(double x, double y) {
#pragma STDC FENV_ACCESS ON
    return x + y;
  }
  double d(double x, double y) { return x + y; }
  double e(double x, double y, double z) {
    double r = x * y + z;
    {
#pragma clang fp reassociate(on)
      r = r + x + y;
    }
    return r + z + x;
  }
};
double free_after(double x, double y, double z) { return x * y + z; }
double use(F &f) { return f.a(1,2,3)+f.b(1,2,3)+f.c(1,2)+f.d(1,2)+f.e(1,2,3); }
