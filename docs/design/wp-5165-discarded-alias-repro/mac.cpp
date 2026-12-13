template<class A, class B> using First = A;
template<class> constexpr bool T1 = false;
struct X { using a = int; };
#define APPLY(F) T1<F<int, void(typename T::a)>>
#define APPLY2(F) T1<F<int, typename T::a*>>
template<class T> void m1(T) noexcept(APPLY(First)) {}
template<class T> void m2(T) noexcept(APPLY2(First)) {}
void u() { m1(X{}); m2(X{}); }
