using info = decltype(^^int);
struct S { template<class U> int mt(); template<class U> struct MC { }; };
constexpr info a1 = ^^S::template mt<int>;  auto c1 = &S::template mt<int>;
constexpr info a2 = ^^S::template MC<int>;  S::template MC<int> c2;
