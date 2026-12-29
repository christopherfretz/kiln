auto make() {
  return [](auto x) { return x + 1; };
}
int use() {
  auto f = make();
  return f(2);
}
