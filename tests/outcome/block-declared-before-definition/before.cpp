inline void f() {
  struct L;
  struct L {
    __attribute__((used)) static int k() { return 1; }
  };
}
int g() { return 0; }
