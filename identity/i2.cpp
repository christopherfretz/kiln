template <class...> using V = void;
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; }; struct N {};
template <class X, class Y> constexpr int same = 1; template <class X> constexpr int same<X, X> = 2;
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, T *> f(T *);
template <class T> Et<sizeof(V<decltype(T::x)> *) == 8, T *> f(T *) { return 0; }
int main() { return sizeof(*f((A *)0)); }
