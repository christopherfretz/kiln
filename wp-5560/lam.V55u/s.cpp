constexpr auto lam = [](int v) { return v; };
template <unsigned long N> struct P {};
template <class T> using A = P<sizeof(^^lam)>;  // main: cert=1, now cert=0
template <class T> using B = P<sizeof(lam)>;    // cert=0 on both
A<int> a;
B<int> b;
