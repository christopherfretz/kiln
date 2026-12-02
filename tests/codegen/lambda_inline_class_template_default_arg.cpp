// An instantiated member function of a class template keeps per-parameter
// numbering for its in-class defaults, also when defined out of line.
template<class T> struct C {
  static int in(T x, int y = [] { return 3; }()) { return x + y; }
  static constexpr int out(T x, int y = [] { return 5; }());
};
template<class T> constexpr int C<T>::out(T x, int y) { return x + y; }
int use() { return C<int>::in(1) + C<long>::out(1L); }
