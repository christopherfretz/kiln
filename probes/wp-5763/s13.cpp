namespace acme { struct Q {}; }
template <class T> struct Sink {};
template <class T> struct Z {
  friend auto h(Z *) { return acme::Q{}; }
  friend auto h(Z *, int) { return acme::Q{}; }
};
auto h(Z<int> *);
auto h(Z<int> *, int);
template struct Z<int>;
namespace acme { int operator+(Sink<int>, Q (*)(Z<int> *)); int touch(Sink<int>, Q (*)(Z<int> *)); int bad(Sink<int>, Q (*)(Z<int> *)); }
template <class T, class F = decltype(h((Z<T> *)0))> typename F::none operator+(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int operator+(Sink<T>, acme::Q (*)(Z<int> *));
#ifdef PLAIN
template <class T, class F = decltype(h((Z<T> *)0))> typename F::none touch(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int touch(Sink<T>, acme::Q (*)(Z<int> *));
int c = touch(Sink<int>{}, &h);
#elif defined BAD
template <class T, class F = decltype(h((Z<T> *)0))> typename F::none bad(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int bad(Sink<T>, int *);
int d = bad(Sink<int>{}, &h);
#else
int a = Sink<int>{} + &h;
int b = Sink<int>{} + &h;
#endif
