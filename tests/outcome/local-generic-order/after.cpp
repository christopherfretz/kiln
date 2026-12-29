auto make() {
  return [](auto x) { return x + 1; };
}
long second() { return make()(3L); }
int first() { return make()(2); }
