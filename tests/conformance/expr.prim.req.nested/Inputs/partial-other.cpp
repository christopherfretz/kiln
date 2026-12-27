struct X {};
struct Y { char c[2]; };
template <bool> struct B {};
template <class T, class W> struct M {
  static constexpr int n = sizeof(W);
  template <class U> using A = B<requires { requires sizeof(T) == 1 && n == 1 && sizeof(U) == 4; }>;
};
template <class V> int h(typename M<X, Y>::template A<V> *, V) { return 2; }
int other() { return h((B<false> *)nullptr, 1); }
