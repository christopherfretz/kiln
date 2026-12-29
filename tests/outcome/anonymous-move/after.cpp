namespace b {
struct E {
  union { int left; int right; };
  E() : left() {}
  int get() const { return left; }
};
int f(E &e) { return e.left; }
}
