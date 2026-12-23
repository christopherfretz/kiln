template <class...> using V = void;
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; }; struct N {};
template <class X, class Y> constexpr int same = 1; template <class X> constexpr int same<X, X> = 2;
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, long> f(T *) { return 0; }
template <class T> Et<true, long> h(T *) { return 0; }
template <class T> long k(T *) { return 0; }
int main() { return f((A *)0) + h((A *)0) + k((A *)0); }
