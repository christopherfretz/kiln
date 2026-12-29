int f() {
  union {
    struct { int a = 1; int b; };
    long l;
  };
  return a;
}

int g() {
  union {
    struct { int a = 1; int b; };
    long l;
  };
  return a;
}
