export module discarded_statement;
export inline int started = 0;
int start(int i) {
  started |= 1 << i;
  return i;
}
export template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);

export inline int local_class() {
  if constexpr (false) {
    struct Q { int f() { return X<0>::m; } };
  }
  return 0;
}
export inline int never_called() {
  if constexpr (false) {
    (void)[](auto) { return X<1>::m; };
  }
  return 0;
}
export template <class T> int depends() {
  if constexpr (sizeof(T) == 1) {
    return [](auto) { return X<sizeof(T) + 1>::m; }(0);
  } else {
    return [](auto) { return X<sizeof(T) + 2>::m; }(0);
  }
}
