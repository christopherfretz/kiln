template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; template <class U> struct Q { static int s; }; };
template <class T> int f(E<T> &x) { return x.E<T>::m+E<T>::s; }
template int f(E<int> &);
