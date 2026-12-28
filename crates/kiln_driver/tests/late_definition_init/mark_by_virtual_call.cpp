// A virtual function called by the syntax of an operator.
struct B {
  virtual constexpr int operator()() const { return 0; }
};
struct D : B {
  constexpr int operator()() const override;
};
constexpr D d;
constexpr int call(const B &b) { return b(); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = call(d);
int r = X<int>::m;
constexpr int D::operator()() const { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
