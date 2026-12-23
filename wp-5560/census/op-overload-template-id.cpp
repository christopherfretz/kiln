using info = decltype(^^int);
template<class T> int ft(T); template<class T> int ft(T*);
constexpr info a1 = ^^ft<int>;
