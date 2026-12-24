template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) struct C { using type = T; };
template <class T> struct S { using type = C<sizeof(V<decltype(T::x)> *) != 0, long>; };
S<A> s;
