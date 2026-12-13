// Which contexts substitute a discarded alias argument, and non-alias folding.
template<bool> struct Sel {};
template<class> constexpr bool T1 = false;
template<class> struct Box {};
template<class A, class B> using First = A;
template<class...> using Void = void;
struct X { using a = int; };
template<class T> First<int, typename T::a> k1(T) { return 0; }
template<class T> void k2(T, First<int, typename T::a> = 0) {}
template<class T> void k3(T) { First<int, typename T::a> v = 0; (void)v; }
template<class T> void k4(T) { (void)sizeof(First<int, typename T::a>); }
template<class T> void k5(T) noexcept(T1<Box<First<int, typename T::a>>>) {}
template<class T> void k6(T) noexcept(T1<Void<typename T::a>>) {}
template<class T> void k7(T) { Box<First<int, typename T::a>> b; (void)b; }
template<class T, class = Void<typename T::a>> void k8(T) {}
// no alias: operand that is not type-dependent, in a template argument
template<class T> void n1(T) noexcept(T1<decltype(sizeof(typename T::a))>) {}
template<class T> void n2(T) noexcept(T1<Box<decltype(sizeof(typename T::a))>>) {}
template<class T> void n3(T) noexcept(T1<Sel<sizeof(sizeof(typename T::a)) == 0>>) {}
template<class T> void n4(T) noexcept(T1<int[sizeof(sizeof(typename T::a))]>) {}
void u() { k1(X{}); k2(X{}); k3(X{}); k4(X{}); k5(X{}); k6(X{}); k7(X{}); k8(X{}); n1(X{}); n2(X{}); n3(X{}); n4(X{}); }
