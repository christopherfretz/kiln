struct M {
  ~M();
  int x;
};

struct D {
  int x;
};

int f() {
  union { int i; M m; };
  i = 1;
  return i;
}

int g() {
  union { int i; D m; };
  i = 1;
  return i;
}
