// A virtual conversion function, called without any syntax.
struct B {
  virtual constexpr operator int() const { return 0; }
};
struct D : B {
  constexpr operator int() const override;
};
constexpr D d;
constexpr int call(const B &b) { return b; }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = call(d);
int r = X<int>::m;
constexpr D::operator int() const { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
