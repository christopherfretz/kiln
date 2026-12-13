// Sites outside the list, reached through a template named inside it.
template<class A, class B> using First = A;
template<class...> struct Box {};
template<class> constexpr bool T1 = false;
struct X { using a = int; };
struct W {};
template<class T> using A2 = typename T::a;
template<class T> using A5 = typename T::a;
template<class T> using A6 = typename T::a;
template<class T, class = typename T::a> struct D2 {};
template<class T, typename T::a = 0> struct D3 {};
template<class U> A5<U> f1(U) { return {}; }
template<class U> void p3(U) noexcept(T1<First<int, A2<U>>>) {}
template<class U> void p4(U) noexcept(T1<First<int, D2<U>>>) {}
template<class U> void p5(U) noexcept(T1<First<int, D3<U>>>) {}
template<class U> void p6(U) noexcept(T1<Box<A6<U>>>) {}
void u() { f1(X{}); p3(X{}); p4(X{}); p5(X{}); p6(X{}); }
