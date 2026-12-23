template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
template<class T, int = sizeof(bad<T>())> int g(int){ return 1; }
int r = g<int>(0);
