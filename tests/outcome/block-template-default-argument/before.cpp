template<class T> int g(int x = [] {
  struct L {
    __attribute__((used)) static int k() { return 1; }
    int v = 3;
  };
  return L{}.v;
}()) { return x; }
int f() { return g<int>(); }
