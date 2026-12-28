// [temp.inst]/11, [basic.def.odr]/8 (WP-5852): a default member
// initializer or default argument first instantiated inside an outer
// default member initializer that nothing uses is used by a later function
// as well: the constructor and the functions it names are defined.
//@ expect: run
//@ std: c++17
//@ strict-diags
template <class T> T value = T(7);
template <class T> int g() { return value<T>; }
struct F {
  int i;
  template <class T> F(T t) : i(value<T> + t) {}
};
template <class T> struct G { F f = T(1); };
template <class T> struct Call { int i = g<T>(); };
template <class T> int gd(T, int i = g<T>()) { return i; }
struct E {
  int i;
  template <class T> E(T, int n = g<T>()) : i(n) {}
};
struct Unused {
  G<int> g{};
  Call<long> call{};
  int i = gd('a');
  int k = [] { return gd(short(1)) + G<short>{}.f.i; }();
  E e = 1u;
};
int main() {
  G<int> a{};
  Call<long> b{};
  E e = 1u;
  return a.f.i + b.i + gd('a') + gd(short(1)) + G<short>{}.f.i + e.i == 8 + 7 + 7 + 7 + 8 + 7 ? 0 : 1;
}
