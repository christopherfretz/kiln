struct E {
  union { int left : 4; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
