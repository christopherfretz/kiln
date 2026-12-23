using info = decltype(^^int);
struct S { template<class U> struct MC { }; };
template<class T> consteval info a6() { return ^^T::template MC; }
constexpr info u = a6<S>();
