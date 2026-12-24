template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) using C = T;
template <class T> C<true, long> f(T);   // no dependent argument at all
