int start(int n);
template <int N> struct Id {};
template <class T> struct X; template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
struct F { int *p; template <class T> F(T) : p(&X<T>::m) {} };
template <class T> int g() { return X<T>::m; }
template <class T> int gd(T, int = g<T>()) { return 0; }
template <class T> constexpr int *cp = &X<T>::m;
template <class T> struct A { F f = T(); int z; };
template <class T> struct G { F f = T(); };
template <class T> struct B { F f = T(); int z; B() = default; };
template <class T> struct Bi { F f = T(); int z = 0; Bi() = default; };
template <class T> struct Bc { F f = T(); int z; constexpr Bc() = default; };
template <class T> struct Bn { F f = T(); int z; Bn() noexcept = default; };
template <class T> struct Bo { F f = T(); int z; Bo(); }; template <class T> Bo<T>::Bo() = default;
template <class T> struct U { F f = T(); int z; U() {} };
template <class T> struct K { int *q = &X<T>::m; constexpr K() {} };
template <class T> struct MB { B<T> q; };
template <class T> struct MBd { B<T> q; MBd() = default; };
template <class T> struct DB : B<T> {};
template <class T> struct DBd : B<T> { DBd() = default; };
template <class T> struct MA { A<T> q; };
template <class T> struct NG { G<T> g{}; };
template <class T> int via(T, int *q = cp<T>) { return 0; }
template <class T> int hh(T, int = gd(T())) { return 0; }
template <class T> int ga(T, G<T> = {}) { return 0; }
inline int f() { if constexpr (false) { struct Q1 { int s() { return gd(Id<1>()); } }; int v1; struct Q2 { int s() { return g<Id<2>>(); } }; int v2; } return 0; }
int l() { struct Q1 { int s() { return gd(Id<1>()); } }; int v1; struct Q2 { int s() { return g<Id<2>>(); } }; int v2; return 0; }
int main() { return f(); }
