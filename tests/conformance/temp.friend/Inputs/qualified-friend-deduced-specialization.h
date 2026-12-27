// Qualified friends that name a specialization of a function template by
// deduction, for qualified-friend-deduced-specialization-{pch,module}-*.cpp:
// in a class, and in a class template with a dependent and a non-dependent
// type, for a namespace and a class qualifier. `E<int>` and `N<int>` are
// instantiated here, the other specializations by the consumer.
struct A {};
template <class U> class D;
template <class U> class N;
namespace acme {
template <class T> int f(T &t) { return t.m; }
template <class T, class V = int> int nondep(T &) { return N<T>::n + N<V>::n; }
} // namespace acme
struct C {
  template <class T> int k(T &t) { return t.m; }
  template <class T, class V = int> int nondep(T &) { return N<T>::n + N<V>::n; }
};
class S {
  friend int ::acme::f(S &);
  friend int C::k(S &);
  int m = 1;
};
template <class U> class D {
  friend int ::acme::f(D &);
  friend int C::k(D<U> &);
  int m = 2;
};
template <class U> class E {
  friend int ::acme::f(E &);
  friend int C::k(E<U> &);
  int m = 3;
};
template <class U> class N {
  friend int ::acme::nondep(A &);
  friend int C::nondep(A &);
  static const int n = 4;
};
template class E<int>;
template class N<int>;
