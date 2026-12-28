// [temp.inst]/11, [dcl.fct.default]/5, [basic.start.dynamic] (WP-5852):
// a dependent default argument, or the default member initializer of a
// class template, used in another default member initializer or default
// argument is instantiated there and potentially evaluated: the static
// data member of a class template that it names is instantiated and
// initialized, although nothing uses the outer initializer.
//@ expect: run
//@ std: c++17
//@ strict-diags
extern "C" int printf(const char *, ...);
bool started[64];
int start(int n) {
  started[n] = true;
  return n;
}
template <int N> struct Id {};
template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
template <class T> int g() { return X<T>::m; }
struct F {
  int *p;
  template <class T> F(T) : p(&X<T>::m) {}
};

// The default member initializer of a class template.
template <class T> struct G { F f = T(); };
template <class T> struct Call { int i = g<T>(); };
template <class T> struct Array { F f[2] = {T(), T()}; };
template <class T> struct Lambda { int i = [] { return X<T>::m; }(); };
template <class T> struct Base : G<T> {};
template <class T> struct Twice { G<T> g{}; };
template <class T> struct Defaulted { F f = T(); Defaulted() = default; };
template <class T> union Union { int i; F f = T(); };
struct Members {
  G<Id<1>> braces{};
  G<Id<2>> copied = {};
  G<Id<3>> value = G<Id<3>>();
  Call<Id<4>> call{};
  Array<Id<5>> array{};
  Lambda<Id<6>> lambda{};
  Base<Id<7>> base{};
  Twice<Id<8>> twice{};
  Defaulted<Id<9>> defaulted{};
  Union<Id<10>> onion{};
  G<Id<11>> elements[2] = {};
  G<Id<12>> *allocated = new G<Id<12>>{};
};
void members(G<Id<13>> = {}, G<Id<14>> = G<Id<14>>());

// A dependent default argument.
template <class T> int gd(T, int = g<T>()) { return 0; }
template <class T> int object(T, F = T()) { return 0; }
template <class T> int aggregate(T, G<T> = {}) { return 0; }
struct E { template <class T> E(T, int = g<T>()) {} };
template <class T> struct M {
  static int s(int = g<T>()) { return 0; }
  M(int = g<T>()) {}
};
struct Arguments {
  int function = gd(Id<15>());
  E converted = Id<16>();
  E direct{Id<17>()};
  int member = M<Id<18>>::s();
  M<Id<19>> constructor{};
  int class_type = object(Id<20>());
  int nested = aggregate(Id<21>());
};
void arguments(int = gd(Id<22>()), E = Id<23>(), E = E(Id<24>()));

// The outer initializer is in a class template nobody instantiates, but
// it does not depend on its parameter.
template <class T> struct Pattern {
  G<Id<25>> g{};
  int i = gd(Id<26>());
};

int main() {
  int missing = 0;
  for (int i = 1; i <= 26; ++i)
    if (!started[i]) {
      printf("not started: %d\n", i);
      ++missing;
    }
  return missing;
}
