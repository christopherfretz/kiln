// A virtual destructor called by delete.
struct B {
  virtual constexpr ~B() {}
};
struct D : B {
  int *p;
  constexpr D(int *q) : p(q) {}
  constexpr ~D() override;
};
constexpr int h() {
  int i = 0;
  B *b = new D(&i);
  delete b;
  return i;
}
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = h();
int r = X<int>::m;
constexpr D::~D() { *p = __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
