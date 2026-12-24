template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) using C = T;
template <class T> struct S { using type = C<sizeof(V<decltype(T::x)> *) != 0, long>; };   // class template, never instantiated
