using info = decltype(^^int);
struct S { template<class U> int mt(); template<class U> struct MC { }; };
constexpr info a1 = ^^S::template mt;
constexpr info a2 = ^^S::template MC;
