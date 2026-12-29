int f() {
  struct Item { int value() { return 4; } } item;
  return item.value();
}
