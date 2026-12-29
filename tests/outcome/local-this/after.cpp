int f(int v) {
  struct C {
    int x;
    int get() { return [this] { return x + 1; }(); }
  };
  C c;
  c.x = v;
  return c.get();
}
