// [temp.friend]/1, [class.access]: positive controls for WP-3889.
// 1. Calling the befriended specialization `g<int>` alone succeeds for all
//    member-access forms (`B::k`, `B{}.s`, `B b; b.s`, private type/static fn,
//    lambda).
// 2. When the whole function template is a friend (`template<class T> friend`),
//    any specialization (`h<double>`) succeeds for all forms.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
template <class T> int g1(T);
template <class T> int g2(T);
template <class T> int g3(T);
template <class T> int g4(T);
class B {
  friend int g1<>(int);
  friend int g2<>(int);
  friend int g3<>(int);
  friend int g4<>(int);
  template <class T> friend int h(T);
  static constexpr int k = 1;
  int s = 1;
  using Secret = int;
  static int secret_fn() { return 2; }
};
template <class T> int g1(T) { return B::k; }
template <class T> int g2(T) { return B{}.s; }
template <class T> int g3(T) { B b; return b.s; }
template <class T> int g4(T) {
  auto lam = [] { return B::k + B::secret_fn(); };
  B::Secret x = lam();
  return x;
}
template <class T> int h(T) {
  B b;
  auto lam = [] { return B::k + B::secret_fn(); };
  B::Secret x = B::k + B{}.s + b.s + lam();
  return x;
}
int ok1 = g1(1);
int ok2 = g2(1);
int ok3 = g3(1);
int ok4 = g4(1);
int ok5 = h(1.0);
