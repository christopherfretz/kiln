// [basic.start.dynamic]/1 (WP-6439): the variables that the initializer of a
// variable template and the body of a generic lambda name start in the order
// in which clang forms the expression again, those of a constexpr function
// where it is called, not in the order in which they are written. The standard
// leaves the order open; clang 19 and 22 have this one, GCC 14 starts the
// variables written in the expression first.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
int order[16], count;
int start(int n) {
  order[count++] = n;
  return n;
}
template <int N> int v = start(N);
template <int N> constexpr int h() { return v<N>; }
template <class T> int w = v<1> + h<3>() + v<2>;
template <int N> struct D {
  int i;
  constexpr D(int n) : i(n) {}
  constexpr ~D() { (void)v<N>; }
};
template <class T> int u = D<6>(v<4>).i + v<5>;
int main() {
  (void)&w<int>;
  (void)&u<int>;
  constexpr int want[] = {1, 3, 2, 4, 6, 5};
  int bad = count != 6;
  for (int i = 0; i < count; ++i) {
    printf("%d ", order[i]);
    bad |= i < 6 && order[i] != want[i];
  }
  return bad;
}
