static __float128 f(__float128 x) { return __builtin_fabsf128(x); }  int main() { return (int)f(-2.0Q) - 2; }
