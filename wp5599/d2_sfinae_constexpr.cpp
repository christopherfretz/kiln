template<class T> constexpr int five(){return 5;}
template<class T> constexpr auto f(int)->decltype(char{five<T>()}, 1){return 1;}
template<class T> constexpr int f(long){return 2;}
static_assert(f<int>(0) == 1);
