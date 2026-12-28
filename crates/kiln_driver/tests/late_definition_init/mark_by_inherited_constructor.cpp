// An inheriting constructor runs the one of the base.
struct B0 {
  int x;
  constexpr B0(int);
};
struct B1 : B0 {
  using B0::B0;
};
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = B1(3).x;
int r = X<int>::m;
constexpr B0::B0(int) : x(__builtin_is_constant_evaluated() ? 1 : 2) {}
int main() { return X<int>::m; }
