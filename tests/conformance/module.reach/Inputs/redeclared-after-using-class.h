#ifndef REDECLARED_AFTER_USING_CLASS_H
#define REDECLARED_AFTER_USING_CLASS_H
struct B {
  int m(int, int);
  int m(long);
};
struct D : B {
  using B::m;
};
inline int B::m(int, int b = 5) { return b; }
inline int B::m(long) { return 2; }
#endif
