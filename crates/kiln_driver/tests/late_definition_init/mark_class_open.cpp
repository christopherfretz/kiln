// The use is in a member function of `S`, whose bodies see all of `S`: marked all the same, `g` comes later.
template <class T> int v = T::g();
struct S {
  int use() { return v<S>; }
  static constexpr int g() { return 5; }
};
int main() { return S().use(); }
