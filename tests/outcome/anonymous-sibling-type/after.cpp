struct E {
  union { struct { long a; long b; }; long c; };
};
long g(E &e) { return e.c; }
