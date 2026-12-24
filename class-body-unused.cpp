template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) struct C { using type = T; };
template <class T> void f(T) { C<sizeof(V<decltype(T::x)> *) != 0, long> *v; }
