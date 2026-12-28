// The same with `g` before the use.
template <class T> int v = T::g();
struct S {
  static constexpr int g() { return 5; }
  int use() { return v<S>; }
};
int main() { return S().use(); }
