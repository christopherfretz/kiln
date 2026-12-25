export module redeclared_hidden_base;
struct B {
  int m(int, int);
  int m(long);
};
export struct D : B {
  using B::m;
};
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
