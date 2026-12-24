// [temp.inst]/11 (WP-5852): what a default argument or default member
// initializer names through another one, which nothing uses, is emitted
// in clang's order.
int f();
template<class T> struct X { static int m; };
template<class T> int X<T>::m = f();
template<class T> int g() { return X<T>::m; }
struct F { int *p; template<class T> F(T) : p(&X<T>::m) {} };
template<class T> struct G { F f = T(1); };
template<class T> int gd(T, int i = g<T>()) { return i; }
template<class T> struct H { G<T> g{}; };
struct S {
  G<int> a{};
  int b = gd(1L);
  H<short> c{};
};
int a() { return X<char>::m; }
struct S2 {
  int b = gd('a');
  G<unsigned> a{};
};
int c() { return X<bool>::m; }
