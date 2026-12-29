struct S {
  unsigned long a = 0, b = 0;
};
struct X {
  S s;
  template <class T>
  void g(T) {
    s = S();
  }
};
void u(X &x) {
  x.g(1);
}
