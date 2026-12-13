template<class A, class B> using First = A;
template<class> constexpr bool T1 = false;
template<class> struct Box {};
struct X { using a = int; };
template<class T> void h1(T) noexcept(T1<First<int, void(typename T::a)>>) {}
template<class T> void h2(T) noexcept(T1<First<int, int (*)(typename T::a)>>) {}
template<class T> void h3(T) noexcept(T1<First<int, Box<void(typename T::a)>>>) {}
template<class T> void h4(T) { static_assert(!T1<First<int, void(typename T::a)>>); }
template<class T> constexpr bool v5 = T1<First<int, void(typename T::a)>>;
template<class T> void h6(T) noexcept(T1<First<int, typename T::a*>>) {}
void u() { h1(X{}); h2(X{}); h3(X{}); h4(X{}); (void)v5<X>; h6(X{}); }
