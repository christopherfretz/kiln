constexpr auto lam = [](int v) { return v + 1; };
struct S { static int f(long); static int g(long); };
int S::f(decltype(lam(1), 1L)) { return 0; }
int S::g(long) { return 0; }
template <unsigned long R> struct P {};
template <class T> using A1 = P<sizeof(^^T::f)>;
template <class T> using A2 = P<sizeof(&T::f)>;
template <class T> using B1 = P<sizeof(^^T::g)>;
template <class T> using B2 = P<sizeof(&T::g)>;
template <class T> using C1 = P<sizeof(^^S::f)>;
template <class T> using C2 = P<sizeof(&S::f)>;
template <class T> using D1 = P<sizeof(^^S::g)>;
template <class T> using D2 = P<sizeof(&S::g)>;
A1<S> a1; A2<S> a2; B1<S> b1; B2<S> b2; C1<S> c1; C2<S> c2; D1<S> d1; D2<S> d2;
