struct E {
  union { struct { int a; int b; }; long c; };
};
long g(E &e) { return e.c; }
