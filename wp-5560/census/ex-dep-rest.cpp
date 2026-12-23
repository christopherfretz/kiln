using info = decltype(^^int);
struct S { int a; static int s; int g(); struct M { }; int operator()(int); enum { me }; };
template<class T> consteval info a7() { return ^^T::operator(); }
template<class T> consteval info a9() { return ^^T::~T; }
template<class T> consteval info a1() { return ^^T::a; }
constexpr info u[] = { a7<S>(), a9<S>(), a1<S>() };
