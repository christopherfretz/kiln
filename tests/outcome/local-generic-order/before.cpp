auto make() {
  return [](auto x) { return x + 1; };
}
int first() { return make()(2); }
long second() { return make()(3L); }
