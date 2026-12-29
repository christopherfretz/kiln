struct E {
  union { int extra; };
  union { int left; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
