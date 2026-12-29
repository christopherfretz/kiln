template <auto V> int f() { return 1; }
int g() {
  struct L { unsigned x = 0; int y = 5; };
  return f<L{}>();
}
