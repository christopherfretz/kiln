struct E {
  union { int left; int right; };
  E() : right() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
