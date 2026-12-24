#ifndef PRE
#define PRE
struct Y { static constexpr bool v = true, w = true, z = false; };
template<class T> concept C1 = T::v;
template<class T> concept C2 = C1<T> && T::w;
template<class T> concept Any = true;
template<class T> struct Box {};
template<class T> struct Prim;
template<class T> struct Vt { static constexpr int v = 0; };
template<class T> constexpr int pv = 0;
template<class T> struct Gd { Gd(T); };
#endif
