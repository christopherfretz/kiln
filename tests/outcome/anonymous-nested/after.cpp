struct E {
  union { struct { int left; int Line; }; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
