template<bool> struct Sel {};
template<bool C, class B = void> using G = Sel<C>;
template<bool C, class... B> using GP = Sel<C>;
template<class> constexpr bool T1 = false;
struct X { using a = int; };
template<class T> void l1(T) noexcept(T1<G<1 < 2, void(typename T::a)>>) {}
template<class T> void l2(T) noexcept(T1<G<1 < 2, typename T::a*>>) {}
template<class T> void l3(T) noexcept(T1<GP<1 < 2, typename T::a*>>) {}
template<class T> void l4(T) { static_assert(!T1<G<1 < 2, typename T::a>>); }
void u() { l1(X{}); l2(X{}); l3(X{}); l4(X{}); }
