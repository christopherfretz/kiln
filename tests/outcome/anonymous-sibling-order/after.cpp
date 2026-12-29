struct E {
  union { struct { int b; int a; }; long c; };
};
long g(E &e) { return e.c; }
