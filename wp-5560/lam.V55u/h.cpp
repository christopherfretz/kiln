constexpr auto lam = [](int v) { return v + 1; };
constexpr int one = 1;
template <unsigned long R> struct P {};
template <class T> using A = P<sizeof(^^lam)>;
template <class T> using B = P<sizeof(^^one)>;
template <class T> using C = P<sizeof(lam)>;
template <class T> using D = P<sizeof(one)>;
A<int> a; B<int> b; C<int> c; D<int> d;
