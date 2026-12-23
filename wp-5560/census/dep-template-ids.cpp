using info = decltype(^^int);
template<class T> struct CT { }; template<class T> int ft(); template<class T> constexpr int vt = 1; template<class T> using AT = CT<T>; namespace n { template<class T> int gt(); }
template<class T> consteval info a1() { return ^^CT<T>; }
template<class T> consteval info a2() { return ^^ft<T>; }
template<class T> consteval info a3() { return ^^vt<T>; }
template<class T> consteval info a4() { return ^^AT<T>; }
template<class T> consteval info a5() { return ^^n::gt<T>; }
template<class T> auto c2() { return &ft<T>; }
template<class T> int c3() { return vt<T>; }
template<class T> auto c5() { return &n::gt<T>; }
constexpr info u[] = { a1<int>(), a2<int>(), a3<int>(), a4<int>(), a5<int>() };
auto z2 = c2<int>(); auto z3 = c3<int>(); auto z5 = c5<int>();
