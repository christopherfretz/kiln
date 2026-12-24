template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; template <class U> struct Q { static int s; }; };
template <class T> struct C : E<T> { int f(C &x) { return x.E<T>::m; } int h(C &x) { return x.E<T>::g(); } };
template struct C<int>;
