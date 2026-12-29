int f() {
  struct C { int get() { return 2; } };
  C c;
  return c.get();
}
