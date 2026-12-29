auto make() {
  struct C {
    int left() { return 1; }
    int right() { return 2; }
  };
  C c;
  return c;
}
int use() { return make().right(); }
