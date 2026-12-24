export module cca;
export template <class T, int N> concept Small = sizeof(T) <= N;
export template <Small<4> T> int f(T);
export template <class T> requires Small<T, 4> int g(T);
export int h(Small<4> auto);
export template <class T> Small<4> auto r(T);
export template <Small<4> auto V> int w();
export template <class T> Small<5 - 1> auto q(T) { return 8; }
export template <Small<4> T> struct C {
  int m();
  template <Small<1> U> int n(U);
};
