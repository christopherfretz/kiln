int f() {
  struct Item { int value() { return 6; } } item;
  return item.value();
}
