inline unsigned long use() {
  int n = 3;
  return [](auto v) { return v + sizeof(n); }(1);
}
