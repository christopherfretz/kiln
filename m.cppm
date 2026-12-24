export module m;
export int f();
export constexpr int len = 3;
export template <class T> struct X { static int m; };
template <class T> int X<T>::m = f();
export template <class T> int g() { return X<T>::m; }
export template <class T> int gd(T, int i = g<T>()) { return i; }
export template <int N> int var = f();
export template <class T> int vd(T, int i = var<sizeof(T)>) { return i; }
export struct S { int a = gd(1); int b = vd('a'); };
export template <class T> struct G { int g = gd(T(1)); int h = vd(T(1)); };
export template <class T> struct TS { G<T> a{}; };
export inline int hd(long, int a = gd(1L)) { return a; }
export inline int mk() { S s{}; return s.a + hd(1); }
export inline int kk() { if constexpr (false) { gd(2u); vd(short(1)); hd(2); } return len; }
