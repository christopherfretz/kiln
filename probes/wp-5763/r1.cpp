struct Q {};
template <class T> struct Z {
  static auto h(int) { return Q{}; }
  static auto h(char) { return Q{}; }
};
Q (*p)(int) = &Z<int>::h;
