// [temp.friend]/1, [class.access]: when only one specialization of a function
// template is a friend (`friend int g<>(int);`), access checks in the template
// body that relied on that speculative friend grant (non-dependent qualified-id
// `B::k`, member access on a temporary `B{}.s`, named variable `b.s`, private
// type alias `B::Secret`, private static member function `B::secret_fn()`, and
// a lambda inside the body) MUST be re-checked in every non-friend
// instantiation (`g<double>`) (WP-3889).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 47:42 error "'k' is a private member of 'B'"
//@ diag: 53:12 note "in instantiation of function template specialization 'g1<double>' requested here"
//@ diag: 42:24 note "implicitly declared private here"
//@ diag: 48:43 error "'s' is a private member of 'B'"
//@ diag: 54:12 note "in instantiation of function template specialization 'g2<double>' requested here"
//@ diag: 43:7 note "implicitly declared private here"
//@ diag: 49:46 error "'s' is a private member of 'B'"
//@ diag: 55:12 note "in instantiation of function template specialization 'g3<double>' requested here"
//@ diag: 43:7 note "implicitly declared private here"
//@ diag: 50:35 error "'Secret' is a private member of 'B'"
//@ diag: 56:12 note "in instantiation of function template specialization 'g4<double>' requested here"
//@ diag: 44:9 note "implicitly declared private here"
//@ diag: 51:42 error "'secret_fn' is a private member of 'B'"
//@ diag: 57:12 note "in instantiation of function template specialization 'g5<double>' requested here"
//@ diag: 45:14 note "implicitly declared private here"
//@ diag: 52:58 error "'k' is a private member of 'B'"
//@ diag: 58:12 note "in instantiation of function template specialization 'g6<double>' requested here"
//@ diag: 42:24 note "implicitly declared private here"
template <class T> int g1(T);
template <class T> int g2(T);
template <class T> int g3(T);
template <class T> int g4(T);
template <class T> int g5(T);
template <class T> int g6(T);
class B {
  friend int g1<>(int);
  friend int g2<>(int);
  friend int g3<>(int);
  friend int g4<>(int);
  friend int g5<>(int);
  friend int g6<>(int);
  static constexpr int k = 1;
  int s = 1;
  using Secret = int;
  static int secret_fn() { return 2; }
};
template <class T> int g1(T) { return B::k; }
template <class T> int g2(T) { return B{}.s; }
template <class T> int g3(T) { B b; return b.s; }
template <class T> int g4(T) { B::Secret x = 1; return x; }
template <class T> int g5(T) { return B::secret_fn(); }
template <class T> int g6(T) { auto lam = [] { return B::k; }; return lam(); }
int bad1 = g1(1.0);
int bad2 = g2(1.0);
int bad3 = g3(1.0);
int bad4 = g4(1.0);
int bad5 = g5(1.0);
int bad6 = g6(1.0);
