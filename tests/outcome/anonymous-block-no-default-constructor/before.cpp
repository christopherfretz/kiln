struct M {
  M(const M &) = default;
  int x;
};

struct D {
  D() = default;
  D(const D &) = default;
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
