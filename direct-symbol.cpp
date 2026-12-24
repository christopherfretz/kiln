template <class...> using V = void; struct A { int x; };
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <class T> Et<(sizeof(V<decltype(T::x)> *) != 0), long> k(T *) { return 5; }
A a; int main() { return (int)k(&a); }
