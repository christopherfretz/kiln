struct M {
  M();
  M(const M &);
  M &operator=(M &&) noexcept;
  ~M();
};
struct S {
  M m;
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
