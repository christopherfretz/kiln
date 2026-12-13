// Membership battery: every site below is under an alias argument list.
template<bool> struct Sel {};
template<class> constexpr bool T1 = false;
template<class...> struct Box {};
template<class A, class B> using First = A;
template<class A, class... B> using Head = A;
template<class A, class B = int> using Dflt = A;
template<int N, class B> using NFirst = Sel<(N > 0)>;
template<class A, template<class...> class TT> using FirstTT = A;
template<class T> using Ptr = T*;
template<bool C, class T = void> struct EnableIf {};
template<class T> struct EnableIf<true, T> { using type = T; };
template<bool C, class T = void> using EnableIfT = typename EnableIf<C, T>::type;
template<class T> struct C { template<class A, class B> using Mem = A; };
struct X { using a = int; template<class...> struct tt {}; static constexpr int n = 1; };
// non-type arguments with < and >>
template<class T> void a1(T) noexcept(T1<NFirst<(2 >> 1), typename T::a*>>) {}
template<class T> void a2(T) noexcept(T1<NFirst<1 < 2, typename T::a*>>) {}
template<class T> void a3(T) noexcept(T1<NFirst<T::n < 2, typename T::a*>>) {}
// parenthesized / function / array / pointer forms
template<class T> void a4(T) noexcept(T1<First<int, int (*(typename T::a))[2]>>) {}
template<class T> void a5(T) noexcept(T1<First<int, char[sizeof(typename T::a)]>>) {}
// packs
template<class T, class... U> void a6(T, U...) noexcept(T1<Head<int, typename U::a...>>) {}
template<class T> void a7(T) noexcept(T1<Head<int, char, typename T::a, long>>) {}
// alias member of a class template, named through the class
template<class T> void a8(T) noexcept(T1<typename C<int>::template Mem<int, typename T::a>>) {}
template<class T> void a9(T) noexcept(T1<typename C<T>::template Mem<int, typename T::a>>) {}
// lambda and requires-expression inside the argument
template<class T> void b1(T) noexcept(T1<First<int, decltype([](typename T::a v) { return sizeof(typename T::a) + v; })>>) {}
template<class T> void b2(T) noexcept(T1<First<int, Sel<requires { typename T::a; }>>>) {}
// template template argument
template<class T> void b3(T) noexcept(T1<FirstTT<int, T::template tt>>) {}
// nested: discarding alias inside a transparent one and the reverse
template<class T> void b4(T) noexcept(T1<Ptr<First<int, typename T::a>>>) {}
template<class T> void b5(T) noexcept(T1<First<int, Ptr<typename T::a>>>) {}
// transparent aliases only
template<class T> void b6(T) noexcept(T1<Ptr<typename T::a>>) {}
template<class T> void b7(T) noexcept(T1<EnableIfT<(sizeof(typename T::a) > 0), typename T::a>>) {}
template<class T> void b8(T) noexcept(T1<Dflt<typename T::a>>) {}
void u() { a1(X{}); a2(X{}); a3(X{}); a4(X{}); a5(X{}); a6(X{}, X{}); a7(X{}); a8(X{}); a9(X{}); b1(X{}); b2(X{}); b3(X{}); b4(X{}); b5(X{}); b6(X{}); b7(X{}); b8(X{}); }
