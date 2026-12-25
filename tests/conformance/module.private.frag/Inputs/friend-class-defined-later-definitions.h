template <class T> int step(T &t) { return g(t); }
template <class T> struct Virtual { virtual int f(T &t) { return g(t); } virtual ~Virtual() {} };
template <class T> int later(T &t) {
  Virtual<T> v;
  Virtual<T> *volatile p = &v;
  return step(t) == 1 && p->f(t) == 1;
}
template <class T> int Lazy<T>::f() { return g(static_cast<T &>(make())); }
template <class T> int Lazy<T>::v = g(static_cast<T &>(make()));
