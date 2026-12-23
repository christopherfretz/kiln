template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
decltype(int{sizeof(bad<int>())}) x = 0;
