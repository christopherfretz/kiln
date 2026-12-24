template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) struct C { using type = T; };
template <class T> C<true, long> f(T);
