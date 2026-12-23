using info = decltype(^^int);
struct S { template<class U> int mt(); };
template<class T> consteval info a5() { return ^^T::template mt<int>; }
constexpr info u = a5<S>();
