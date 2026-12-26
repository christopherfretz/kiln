extern int started;
inline int start(int i) {
  started += i;
  return i;
}
template <int N> int v = start(N);
template <int N> int f() { return v<N>; }
using Fn = int (*)();
template <Fn P> struct B { static Fn get() { return P; } };
template <int (&R)()> struct Ref { static Fn get() { return R; } };
// Does not read its argument.
template <Fn P> struct Only { int x = 1; };
struct Member {
  Fn pointer(auto, Fn p = B<&f<1>>::get()) { return p; }
  Fn reference(auto, Fn p = Ref<f<10>>::get()) { return p; }
  int only(auto, int i = Only<&f<1000>>{}.x) { return i; }
};
inline Fn from_lambda() {
  return [](auto, Fn p = B<&f<100>>::get()) { return p; }(0);
}
struct Fns { Fn a, b, c; };
Fns from_other();
