template <class...> using V = void;
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; }; struct N {};
template <class X, class Y> constexpr int same = 1; template <class X> constexpr int same<X, X> = 2;
// same type inside the definition: two overloads or one?
template <class T> struct S { Et<sizeof(V<decltype(T::x)> *) != 0, long> g(); };
template <class T> long S<T>::g() { return 0; }
int main() { return sizeof(S<A>().g()); }
