struct E {
  union { struct { int Line; int left; }; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
