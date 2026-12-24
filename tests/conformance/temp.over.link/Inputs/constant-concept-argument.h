template <class T, int N> concept Small = sizeof(T) <= N;
template <Small<4> T> int f(T);
template <class T> requires Small<T, 4> int g(T);
int h(Small<4> auto);
template <class T> Small<4> auto r(T);
template <Small<4> auto V> int w();
template <Small<4> T> struct C {
  int m();
  template <Small<1> U> int n(U);
};
