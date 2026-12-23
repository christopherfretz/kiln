using info = decltype(^^int);
struct S { template<class U> struct MC { }; };
template<class T> consteval info a6() { return ^^typename T::template MC<int>; }
template<class T> typename T::template MC<int> c6();
constexpr info u = a6<S>();
auto z = &c6<S>;
