template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
decltype(char(bad<int>())) x = 0;
