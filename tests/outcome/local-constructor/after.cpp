int f(int n) {
  struct Item {
    int x;
    Item(int v) : x(v + 2) {}
    int value() { return x; }
  };
  Item item(n);
  return item.value();
}
