using info = decltype(^^int);
struct S { struct M { }; };
template<class T> consteval info a1() { return ^^T::M; }
constexpr info u = a1<S>();
