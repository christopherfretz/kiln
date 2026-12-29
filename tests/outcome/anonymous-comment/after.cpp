// left and right share storage.

struct A { int x; };
struct B { int y; };
struct E {
  unsigned index : 31;
  unsigned kind : 1;
  union { A left; B right; };
  E() : index(), kind(), left() {}
  int get() const { return left.x; }
};
int f(E &e) { return e.left.x; }
