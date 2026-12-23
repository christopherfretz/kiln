// C++17. Expected 88 (S: 8, D<A>: 8); kiln at level 19 prints 0.
template <class U, class...> using F = U;
template <class...> constexpr bool always = true;
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; };
template <class T, class U = Et<(always<F<int, decltype(T::x)>>), long>> struct D { U u; };
struct S { Et<true, long> m; };   // does not use D
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", (int)sizeof(S), (int)sizeof(D<A>)); }
