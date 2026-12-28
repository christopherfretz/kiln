// The parts of nested-default-init-{pch,header-unit}-run.cpp: every outer
// initializer is in this header; an inner one used in the consumer again.
extern "C" int printf(const char *, ...);
inline int count[16];
inline int start(int n) { return ++count[n]; }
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
template <class T> int gd(T, int i = g<T>()) { return i; }
struct E {
  template <class T> E(T, int = g<T>()) {}
};

struct S1 { G<Id<1>> a{}; };
struct S2 { int a = gd(Id<2>()); };
struct S3 { E a = Id<3>(); };
void h4(G<Id<4>> = {});
void h5(int = gd(Id<5>()));
struct S6 { G<Id<6>> a{}; };
struct S7 { int a = gd(Id<7>()); };
