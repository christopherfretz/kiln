namespace acme { struct Q {}; }
template <class T> struct Sink {};
template <class T> struct Z {
  friend auto h(Z *) { return acme::Q{}; }
  friend auto h(Z *, int) { return acme::Q{}; }
};
auto h(Z<int> *);
auto h(Z<int> *, int);
template struct Z<int>;
namespace acme { int operator+(Sink<int>, char); }
template <class T, class F = decltype(h((Z<T> *)0))> typename F::none operator+(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int operator+(Sink<T>, int *);
int a = Sink<int>{} + &h;
int b = Sink<int>{} + &h;
