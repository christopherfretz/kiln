template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; template <class U> struct Q { static int s; }; };
template <class T> int f() { return E<T>::template Q<T>::s+E<T>::template Q<T>::s; }
template int f<int>();
