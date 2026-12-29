int f(int n) {
  auto a = [](int x) { return x + 2; };
  auto b = [](int x) { return x + 1; };
  return a(n) - b(n);
}
