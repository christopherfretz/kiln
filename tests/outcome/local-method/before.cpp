int f() {
  struct C { int get() { return 1; } };
  C c;
  return c.get();
}
