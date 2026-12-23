using info = decltype(^^int);
template<int N> constexpr info a1 = ^^N;
constexpr info u = a1<1>;
