template <class...> using V = void; struct A { int x; };
template <bool B, class T> requires (!B) constexpr int C = 1;
template <class T> struct S { static constexpr int v = C<sizeof(V<decltype(T::x)> *) != 0, long>; };
S<A> s; int k = S<A>::v;
