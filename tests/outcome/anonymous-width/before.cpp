struct E {
  union { int left : 3; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
