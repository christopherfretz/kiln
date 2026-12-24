template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; };
template <class T> struct H { template <class U> struct W { static int s; int m; }; };
template <class T> struct C : H<T>::template W<T> { int f(C &x) { return x.H<T>::template W<T>::m; } };
template struct C<int>;
