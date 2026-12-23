// C++17. Expected 88 (S: 8, D<A>: 8); kiln at level 19 prints 0.
template <class...> using V = void;
template <class X, class Y> struct is_same { static constexpr bool value = false; }; template <class X> struct is_same<X, X> { static constexpr bool value = true; };
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; };
template <class T, class U = Et<(is_same<void, V<decltype(T::x)>>::value), long>> struct D { U u; };
struct S { Et<true, long> m; };   // does not use D
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", (int)sizeof(S), (int)sizeof(D<A>)); }
