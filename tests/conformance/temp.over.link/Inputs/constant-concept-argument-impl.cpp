module cca;
template <Small<4> T> int f(T) { return 1; }
template <class T> requires Small<T, 4> int g(T) { return 2; }
int h(Small<4> auto) { return 3; }
template <class T> Small<4> auto r(T) { return 4; }
template <Small<4> auto V> int w() { return 7; }
template <Small<4> T> int C<T>::m() { return 5; }
template <Small<4> T> template <Small<1> U> int C<T>::n(U) { return 6; }
template int f(int);
template int g(int);
template int h(int);
template int w<1>();
template struct C<int>;
template int C<int>::n(char);
