using info = decltype(^^int);
template<class T> consteval info a1() { return ^^T::a; }
template<class T> consteval info a2() { return ^^T::s; }
template<class T> consteval info a3() { return ^^T::g; }
template<class T> consteval info a4() { return ^^typename T::M; }
template<class T> consteval info a5() { return ^^T::template mt<int>; }
template<class T> consteval info a6() { return ^^T::template MC; }
template<class T> consteval info a7() { return ^^T::operator(); }
template<class T> consteval info a8() { return ^^T::me; }
template<class T> consteval info a9() { return ^^T::~T; }
template<class T> auto c1() { return &T::a; }
template<class T> auto c3() { return &T::g; }
template<class T> typename T::M c4();
template<class T> auto c5() { return &T::template mt<int>; }
template<class T> auto c7() { return &T::operator(); }
template<class T> int c8() { return T::me; }
struct S { int a; static int s; int g(); struct M { }; template<class U> int mt(); template<class U> struct MC { }; int operator()(int); enum { me }; };
constexpr info u[] = { a1<S>(), a2<S>(), a3<S>(), a4<S>(), a5<S>(), a6<S>(), a7<S>(), a8<S>(), a9<S>() };
auto z1 = c1<S>(); auto z3 = c3<S>(); auto z5 = c5<S>(); auto z7 = c7<S>(); auto z8 = c8<S>();
