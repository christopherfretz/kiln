//@ written-refs: current-instantiation-relinked-leading-type.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template<class X> struct Traits { using size_type = unsigned; using dep = X; };
template<class T> struct C {
  using TrD = Traits<T>;
  typename TrD::size_type g(); typename TrD::dep h();
};
template<class T> typename C<T>::TrD::size_type C<T>::g() { return 0; }
template<class T> typename C<T>::TrD::dep C<T>::h() { return 0; }
template<class T> struct D {
  using TrD = Traits<T>;
  using ST = typename TrD::size_type;
  ST call();
};
template<class T> typename D<T>::TrD::size_type D<T>::call() { return 0; }
template<class T> struct E {
  template<class U> struct In { using Z = int; };
  static typename E<T>::template In<T>::Z f();
};
template<class T> typename E<T>::template In<T>::Z E<T>::f() { return 0; }
int run() { C<int> c; D<int> d; return (int)(c.g() + d.call()) + c.h() + E<int>::f(); }
