namespace old {
static int f(int v) {
  auto a = [](int x) { return [x] { return x; }(); };
  return a(v);
}
}
