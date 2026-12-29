struct E {
  union { struct { char tag; int value; }; long raw; };
};
int f(E &e) { return e.value; }
