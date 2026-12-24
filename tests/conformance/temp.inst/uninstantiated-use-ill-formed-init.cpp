// [temp.res.general]/6, [temp.inst]/4 (WP-5878): the definition of a
// static data member that only an uninstantiated template names is not
// instantiated, so its initializer is never checked.
//@ expect: ok
//@ std: c++17
template <class T> struct B { static int m; };
template <class T> int B<T>::m = T::nope;
template <class T> int f() { return B<int>::m; }
template <class T> struct C {
  int g() { return B<int>::m; }
  int i = B<int>::m;
};
C<int> *c;
auto l = [](auto) { return B<int>::m; };
