// [temp.inst]/3, /11 (WP-5852): what a default member initializer or
// default argument names itself is used only where that initializer is
// used, and an initializer that nothing requires is not instantiated.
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
template <class T> struct G { F f = T(); };
template <class T> int gd(T, int = g<T>()) { return 0; }

struct Direct {
  F f = Id<1>();
  int i = g<Id<2>>();
};
void direct(F = Id<4>(), int = g<Id<5>>());
struct Unused {
  G<Id<6>> plain;
  G<Id<7>> *pointer = nullptr;
  int given = gd(Id<8>(), 0);
};
template <class T> struct Dependent {
  G<T> g{};
  int i = gd(T());
};
int size = sizeof(Dependent<Id<9>>);
template <class T> struct Outer { G<T> g{}; };
struct Holder { Outer<Id<10>> *outer = nullptr; };
template <class T> void parameter(T, G<T> = {}, int = gd(T()));
void given() { (void)sizeof((parameter(Id<11>(), G<Id<11>>{F(Id<12>())}, 0), 0)); }

int main() {
  int extra = 0;
  for (int i = 1; i <= 11; ++i)
    if (started[i]) {
      printf("started: %d\n", i);
      ++extra;
    }
  return extra;
}
