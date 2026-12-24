// [temp.inst]/11, [dcl.fct.default]/5 (WP-5852): a default initializer that
// uses another one between two uses of its own keeps both of those with
// itself: neither variable is started while nothing uses the initializer,
// and both are defined and started once something does. The variable that the
// nested initializer reads is started either way.
//@ expect: run
//@ std: c++17
//@ strict-diags
extern "C" int printf(const char *, ...);
int started = 0;
int start(int n) {
  started |= 1 << n;
  return n;
}
template <int N> struct Id {};
template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
template <class T> int g() { return X<T>::m; }
template <class T> int gd(T, int = g<T>()) { return 0; }
template <class T> struct G { int i = g<T>(); };

struct Unused {
  int argument = g<Id<1>>() + gd(Id<2>()) + g<Id<3>>();
  int member = g<Id<4>>() + (G<Id<5>>{}, 0) + g<Id<6>>();
};
void unused(int = g<Id<7>>() + gd(Id<8>()) + g<Id<9>>());
struct Used {
  int i = g<Id<10>>() + gd(Id<11>()) + g<Id<12>>();
};

int main() {
  int want = 1 << 2 | 1 << 5 | 1 << 8 | 7 << 10;
  if (started != want) printf("started %x, want %x\n", started, want);
  return started != want || Used{}.i != 22;
}
