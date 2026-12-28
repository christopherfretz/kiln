// A virtual function called through a pointer to it.
struct B {
  virtual constexpr int g() const { return 0; }
};
struct D : B {
  constexpr int g() const override;
};
constexpr D d;
constexpr int call(const B &b, int (B::*p)() const) { return (b.*p)(); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = call(d, &B::g);
int r = X<int>::m;
constexpr int D::g() const { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
