template<class T> inline int x = [] {
  struct L {
    int v = 2;
  };
  return L{}.v;
}();
int f() { return x<int>; }
