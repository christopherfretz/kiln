// [stmt.if]/2, [temp.inst]/11 (WP-5852): from clang 22 a default argument
// or default member initializer used in a discarded statement is discarded
// with it, also through the initializers instantiated for it, in a
// variable's initializer and in the member functions of a local class, one
// nested in such a function too. An unevaluated operand, a lambda and a
// function defined for the use have an evaluation context of their own. In
// clang 19 every initializer has: nothing here is discarded.
//@ expect: run
//@ std: c++17
extern "C" int printf(const char *, ...);
bool started[32];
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
int gn(int, int = g<Id<3>>()) { return 0; }
struct E {
  template <class T> E(T, int = g<T>()) {}
};
template <class T> struct H { G<T> g{}; };
template <class T> int hh(T, int = gd(T())) { return 0; }
template <int N> int var = start(N);
template <int N> int vd(Id<N>, int = var<N>) { return 0; }
template <int N> struct V { int i = var<N>; };
template <int N> constexpr bool address(Id<N>, int *p = &var<N>) { return p != nullptr; }
template <int N> constexpr bool constant = address(Id<N>());
template <int N> constexpr bool in_body() { return constant<N>; }
template <int N> struct Ctor {
  bool b;
  constexpr Ctor() : b(constant<N>) {}
};
template <class T> struct O { T t = T{}; };

// Discarded from clang 22 on.
inline void in_function() {
  if constexpr (false) {
    G<Id<1>>{};
    gd(Id<2>());
    gn(1);
    E{Id<4>()};
    H<Id<5>>{};
    hh(Id<6>());
    G<Id<7>> z{};
    struct Q {
      static int s() { return gd(Id<8>()); }
      G<Id<9>> a;
      Q() : a{} {}
      int nested() {
        struct R {
          int s() { return gd(Id<23>()); }
        };
        return 0;
      }
    };
    vd(Id<17>());
    V<18>{};
  }
}
struct Outer {
  int a = [] {
    if constexpr (false) {
      gd(Id<10>());
      H<Id<11>>{};
      struct Q {
        static int s() { return hh(Id<12>()); }
      };
    }
    return 0;
  }();
};
// Used at both levels.
constexpr int last = 23;
constexpr bool live_at(int i) { return (i >= 13 && i <= 16) || (i >= 19 && i <= 22); }
inline void live() {
  if constexpr (false) {
    (void)sizeof(gd(Id<13>()));
    [] { return gd(Id<14>()); };
    gd(Id<15>());
    H<Id<16>>{};
    vd(Id<19>());
    V<20>{};
    O<Ctor<21>>{};
    [](bool = in_body<22>()) {}();
  }
}
int later() {
  H<Id<16>> h{};
  return gd(Id<15>()) + (h.g.f.p == nullptr) + vd(Id<19>()) + V<20>{}.i;
}
int main() {
  int bad = 0;
  for (int i = 1; i <= last; ++i) {
    bool want = live_at(i) || __clang_major__ < 22;
    if (started[i] != want) {
      printf("%d %s\n", i, want ? "not started" : "started");
      bad = 1;
    }
  }
  return bad;
}
