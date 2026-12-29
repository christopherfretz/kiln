int f(int x) {
  return [&x, y = x + 1] { return x + y; }();
}
