
int f();
constexpr int len = 3;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = f();
template <class T> int g() { return X<T>::m; }
template <class T> int gd(T, int i = g<T>()) { return i; }
template <int N> int var = f();
template <class T> int vd(T, int i = var<sizeof(T)>) { return i; }
struct S { int a = gd(1); int b = vd('a'); };
template <class T> struct G { int g = gd(T(1)); int h = vd(T(1)); };
template <class T> struct TS { G<T> a{}; };
inline int hd(long, int a = gd(1L)) { return a; }
inline int mk() { S s{}; return s.a + hd(1); }
inline int kk() { if constexpr (false) { gd(2u); vd(short(1)); hd(2); } return len; }
int arr[len]; int k() { return 0; }
