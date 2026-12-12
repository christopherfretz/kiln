void takel(int (*)(long));
namespace c3 { struct K; }
template <class T> int f3(typename T::type *) { return 0; }
template <class T> int f3(long) { return 0; }
void q3() { takel(f3<c3::K>); }
namespace t1 { struct K; }
template <class T> auto ft(int) -> typename T::type;
template <class T> int ft(long) { return 0; }
void qt() { takel(ft<t1::K>); }
namespace r1 { struct K {}; int g(K, long); }
template <class T> int fr(decltype(g(T(), 0)) *) { return 0; }
template <class T> int fr(long) { return 0; }
inline int xr1 = fr<r1::K>(nullptr);
