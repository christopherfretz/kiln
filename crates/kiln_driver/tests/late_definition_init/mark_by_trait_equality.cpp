// The same constraint of a defaulted `==`, asked by a static local.
constexpr int f();
template <class T> struct Compared {
  int a;
  bool operator==(const Compared &) const requires(__builtin_constant_p(f() + 0 * sizeof(T)) != 0)
  = default;
};
template <class T> int g() {
  static int v = __is_trivially_equality_comparable(Compared<T>);
  return v;
}
int r = g<int>();
constexpr int f() { return 7; }
int second = __is_trivially_equality_comparable(Compared<int>);
int main() { return g<int>(); }
