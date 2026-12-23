constexpr auto lam = [](int v) { return v + 1; };
constexpr int one = 1;
using info = decltype(^^int);
template <info R> struct Q {};
template <const void *R> struct P {};
template <class T> using A = Q<^^lam>;
template <class T> using B = Q<^^one>;
template <class T> using C = P<sizeof(lam) ? nullptr : nullptr>;
template <class T> using D = P<sizeof(one) ? nullptr : nullptr>;
A<int> a; B<int> b; C<int> c; D<int> d;
template <class T> concept K1 = ^^lam != ^^T;
template <class T> concept K2 = sizeof(lam) != 0;
template <class T> requires K1<T> void f1(T) {}
template <class T> requires K2<T> void f2(T) {}
void h() { f1(1); f2(1); }
