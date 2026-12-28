// The interface of nested-default-init-module-run.cpp: every outer
// initializer is here, each names the start of another variable.
export module nested_default_init;
export inline int count[16];
export int start(int n) { return ++count[n]; }
export template <int N> struct Id {};
export template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
export template <class T> int g() { return X<T>::m; }
export struct F {
  int *p;
  template <class T> F(T) : p(&X<T>::m) {}
};
export template <class T> struct G { F f = T(); };
export template <class T> int gd(T, int i = g<T>()) { return i; }
export int gn(int, int i = g<Id<3>>()) { return i; }
export struct E {
  template <class T> E(T, int = g<T>()) {}
};
export template <class T> struct H { G<T> g{}; };
export template <class T> int hd(T, int i = gd(T())) { return i; }

export struct S1 { G<Id<1>> a{}; };
export struct S2 { int a = gd(Id<2>()); };
export struct S3 { int a = gn(1); };
export struct S4 { E a = Id<4>(); };
export struct S5 { H<Id<5>> a{}; };
export struct S6 { int a = hd(Id<6>()); };
export void h7(G<Id<7>> = {});
export void h8(int = gd(Id<8>()));
export struct S9 {
  int a = [] { return gd(Id<9>()) + *G<Id<9>>{}.f.p; }();
};
export template <class U> struct S10 { int a = gd(Id<10>()); };
export inline void h11() {
  if constexpr (false) {
    [] { return gd(Id<11>()); };
  }
}
