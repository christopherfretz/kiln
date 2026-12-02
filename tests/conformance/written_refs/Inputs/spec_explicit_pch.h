namespace sx {
struct R { struct X { int v; }; };
struct S { struct X { int v; }; };
#define SX_TX typename T::X
template <class T> void f3(typename T::X, typename T::X, typename T::X) {}
template <class T> void e2(typename T::X, typename T::X) {}
template <class T> int m2(T) { SX_TX p; SX_TX q; return p.v + q.v; }
inline int in_prefix() { f3<R>({}, {}, {}); e2<R>({}, {}); return m2(R{}); }
} // namespace sx
