constexpr auto lam = [](int v) { return v + 1; };
enum E { en = lam(1) }; enum F { fn = 1 };
template <unsigned long R> struct P {};
template <class T> using A1 = P<sizeof(^^T::en)>;
template <class T> using A2 = P<sizeof(T::en)>;
template <class T> using B1 = P<sizeof(^^T::fn)>;
template <class T> using B2 = P<sizeof(T::fn)>;
A1<E> a1; A2<E> a2; B1<F> b1; B2<F> b2;
