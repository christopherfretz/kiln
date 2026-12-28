// Not marked, although g++ gives 2: the partial specialization matches only once `Late<int>` can be completed, and what its
// arguments asked for is not kept.
template <class T> struct Late;
template <class T, class = void> struct S {
  static constexpr int v = 2;
};
template <class T> struct S<T, decltype(void(sizeof(Late<T>)))> {
  static constexpr int v = 1;
};
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = S<T>::v;
int r = X<int>::m;
template <class T> struct Late {};
int main() { return X<int>::m; }
