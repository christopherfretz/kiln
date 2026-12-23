template <class T> struct X { using type = T; };
template <class T> int a() { constexpr typename X<T>::type v = 24; return v; }
template <class T> int b() { const typename X<T>::type v = 24; return v; }
template <class T> int c() { const typename X<T>::type &v = 24; return v; }
template <class T> int d() { const int v = 24; return v; }
int run() { return a<int>() + a<long>() + b<int>() + c<int>() + d<int>(); }
