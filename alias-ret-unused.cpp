template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) using C = T;
template <class T> C<sizeof(V<decltype(T::x)> *) != 0, long> f(T);   // function template, never called
